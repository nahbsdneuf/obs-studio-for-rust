//! Native UI state, input handling and actions.
//!
//! `Ui` owns the window framebuffer (`Fb`), the `UiApp`, a snapshot of the
//! app state for drawing, the clickable regions ("hits") of the last frame
//! and the open dialog. `ui_view.rs` holds the drawing code; this file holds
//! the state, mouse/keyboard input, hotkeys and dialog logic.

use crate::app::UiApp;
use crate::fb::{Fb, Key, Mods};
use obs_core::{data, Data, Value};
use std::collections::BTreeMap;
use std::time::Instant;

type Result<T, E = String> = std::result::Result<T, E>;

/// Labels of the settings dialog tabs.
pub const SETTINGS_TABS: [&str; 7] = [
    "Video",
    "Audio",
    "Recording",
    "Streaming",
    "Transition",
    "Collection",
    "Hotkeys",
];

/// Field keys shown on settings tab `tab` (indexes match `Focus::SettingsField`).
pub fn tab_fields(tab: usize) -> &'static [&'static str] {
    match tab {
        0 => &["video.width", "video.height", "video.fps"],
        1 => &["audio.sample_rate", "audio.channels"],
        2 => &[
            "record.dir",
            "record.codec",
            "record.preset",
            "record.crf",
            "record.audio_bitrate",
            "replay.length_ms",
        ],
        3 => &[
            "stream.service",
            "stream.server",
            "stream.stream_key",
            "stream.username",
            "stream.password",
            "stream.url",
            "stream.video_bitrate",
            "stream.audio_bitrate",
        ],
        4 => &["trans.id", "trans.duration_ms"],
        5 => &["collection_path"],
        _ => &[],
    }
}

/// Human label of a settings field key.
pub fn field_label(key: &str) -> &str {
    match key {
        "video.width" => "Base (canvas) width",
        "video.height" => "Output height",
        "video.fps" => "Frames per second",
        "audio.sample_rate" => "Sample rate (Hz)",
        "audio.channels" => "Channels",
        "record.dir" => "Recording folder",
        "record.codec" => "Video codec",
        "record.preset" => "x264 preset",
        "record.crf" => "CRF (0..51)",
        "record.audio_bitrate" => "Audio bitrate",
        "replay.length_ms" => "Replay buffer (ms)",
        "stream.service" => "Service",
        "stream.server" => "Server",
        "stream.stream_key" => "Stream key",
        "stream.username" => "Username",
        "stream.password" => "Password",
        "stream.url" => "URL",
        "stream.video_bitrate" => "Video bitrate",
        "stream.audio_bitrate" => "Audio bitrate",
        "trans.id" => "Transition",
        "trans.duration_ms" => "Duration (ms)",
        "collection_path" => "Collection file",
        other => other,
    }
}

/// True for settings fields that take only digits (or a leading minus).
pub fn numeric_field(key: &str) -> bool {
    !matches!(
        key,
        "record.dir"
            | "record.codec"
            | "record.preset"
            | "record.audio_bitrate"
            | "stream.service"
            | "stream.server"
            | "stream.stream_key"
            | "stream.username"
            | "stream.password"
            | "stream.url"
            | "stream.video_bitrate"
            | "stream.audio_bitrate"
            | "trans.id"
            | "collection_path"
    )
}

/// One action produced by a click.
#[derive(Debug, Clone)]
pub enum Act {
    None,
    SceneSelect(String),
    SceneAdd,
    SceneRemove,
    AddSource,
    ItemSelect(usize),
    ItemVisible(usize),
    ItemRemove,
    ItemMove(i32),
    ItemProps,
    ItemFilters,
    ItemTransform,
    Fader(String, usize),
    Mute(String, usize),
    CycleTransition(i32),
    TransStep(i32),
    TransFieldFocus,
    ToggleStream,
    ToggleRecord,
    ToggleReplay,
    SaveReplay,
    OpenSettings,
    FieldFocus(usize),
    DialogOk,
    DialogCancel,
    DialogTab(usize),
    DialogSelectType(usize),
    DialogPropToggle(usize),
    DialogFilterEdit(usize),
    DialogFilterRemove(usize),
    DialogFilterCycleType(i32),
    DialogFilterAdd,
    DialogHotkeyClear(usize),
    DialogCollectionLoad,
    DialogCollectionSave,
}

/// One clickable row of a properties dialog.
#[derive(Debug, Clone)]
pub struct PropRow {
    pub name: String,
    pub description: String,
    pub kind: String,
    pub value: Value,
    pub items: Vec<String>,
    /// Text form of the value (editable for numbers, text, colors, paths).
    pub text: String,
}

/// Properties dialog: a source or a filter of a scene item.
#[derive(Debug, Clone)]
pub struct PropsState {
    pub title: String,
    /// `source` or `filter`.
    pub kind: String,
    pub name: Option<String>,
    pub scene: Option<String>,
    pub index: Option<usize>,
    pub filter: Option<usize>,
    pub rows: Vec<PropRow>,
}

/// Transform dialog: position, scale, rotation and crop of the selected item.
#[derive(Debug, Clone)]
pub struct TransformState {
    pub scene: String,
    pub index: usize,
    pub source: String,
    /// x, y, scale_x, scale_y, rotation, crop_left, crop_top, crop_right,
    /// crop_bottom.
    pub fields: [String; 9],
}

/// Filters dialog: the filters of the selected item.
#[derive(Debug, Clone)]
pub struct FiltersState {
    pub scene: String,
    pub index: usize,
    pub source: String,
    pub filters: Vec<(String, Data)>,
    pub types: Vec<String>,
    pub type_index: usize,
}

/// Settings dialog state: text of every field plus the hotkey bindings.
#[derive(Debug, Clone)]
pub struct SettingsState {
    pub tab: usize,
    pub fields: BTreeMap<String, String>,
    /// (action, label, binding).
    pub hotkeys: Vec<(String, String, String)>,
}

/// Open dialog (modal).
#[derive(Debug, Clone)]
pub enum Dialog {
    None,
    AddScene {
        name: String,
    },
    AddSource {
        types: Vec<String>,
        sel: Option<usize>,
        name: String,
    },
    Props(PropsState),
    Transform(TransformState),
    Filters(FiltersState),
    Settings(SettingsState),
}

/// Text field that receives typed characters.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Focus {
    None,
    Row(usize),
    SettingsField(usize),
    HotkeyField(usize),
    TransMs,
}

/// The native UI: framebuffer, app, input state and dialog state.
pub struct Ui {
    pub app: UiApp,
    pub fb: Fb,
    /// Snapshot of `app.state()` from the last refresh.
    pub state: Data,
    /// Clickable rectangles of the last frame: (x, y, w, h, action).
    pub hits: Vec<(i32, i32, i32, i32, Act)>,
    /// First hit index of the open dialog (base hits come before it).
    pub dialog_hits_start: usize,
    pub cursor: (i32, i32),
    pub pressed: bool,
    pub mods: Mods,
    pub dialog: Dialog,
    pub focus: Focus,
    pub sel_item: Option<usize>,
    pub drag: Option<(String, usize)>,
    pub levels: BTreeMap<(String, usize), f32>,
    last_levels: Instant,
    /// Transient message shown over the preview / in the dialog: (text,
    /// is_error, when).
    pub message: Option<(String, bool, Instant)>,
    pub trans_ms_text: String,
    /// Fader column rectangles of the last frame (for dragging).
    pub fader_rects: BTreeMap<(String, usize), (i32, i32, i32, i32)>,
}

/// Unwrap an object value.
pub fn as_obj(v: &Value) -> Option<&Data> {
    match v {
        Value::Object(d) => Some(d),
        _ => None,
    }
}

/// Unwrap a string value (empty when not a string).
pub fn as_str(v: &Value) -> &str {
    match v {
        Value::String(s) => s.as_str(),
        _ => "",
    }
}

/// Format a float without a trailing `.0`.
pub fn fmt_float(v: f64) -> String {
    if !v.is_finite() {
        return "0".to_string();
    }
    let rounded = (v * 1000.0).round() / 1000.0;
    if (rounded - rounded.round()).abs() < 1e-9 {
        format!("{}", rounded.round() as i64)
    } else {
        format!("{rounded}")
    }
}

/// Collect the names of every scene in the state.
pub fn scene_names(state: &Data) -> Vec<String> {
    state
        .get_array("scenes")
        .map(|a| {
            a.iter()
                .filter_map(|v| as_obj(v).and_then(|o| o.get_string("name")).map(str::to_string))
                .collect()
        })
        .unwrap_or_default()
}

impl Ui {
    pub fn new(app: UiApp) -> Self {
        let state = app.state();
        Self {
            app,
            fb: Fb::new(1280, 720),
            state,
            hits: Vec::new(),
            dialog_hits_start: 0,
            cursor: (-1, -1),
            pressed: false,
            mods: Mods::default(),
            dialog: Dialog::None,
            focus: Focus::None,
            sel_item: None,
            drag: None,
            levels: BTreeMap::new(),
            last_levels: Instant::now(),
            message: None,
            trans_ms_text: String::new(),
            fader_rects: BTreeMap::new(),
        }
    }

    /// Change the window size (recreates the framebuffer).
    pub fn resize(&mut self, w: u32, h: u32) {
        self.fb = Fb::new(w, h);
        self.hits.clear();
        self.fader_rects.clear();
    }

    /// True while a modal dialog is open.
    pub fn dialog_open(&self) -> bool {
        !matches!(self.dialog, Dialog::None)
    }

    /// Milliseconds until the next automatic redraw: fast while outputs run
    /// or audio meters move, slow when the window is idle.
    pub fn frame_interval_ms(&self) -> u64 {
        if self.app.has_active_outputs() {
            33
        } else if self.scene_has_audio() {
            66
        } else {
            250
        }
    }

    /// Refresh the state snapshot from the app.
    pub fn refresh(&mut self) {
        self.state = self.app.state();
    }

    /// Render one frame into the framebuffer.
    pub fn draw(&mut self) {
        self.refresh();
        self.update_levels();
        self.hits.clear();
        self.dialog_hits_start = 0;
        self.draw_all();
    }

    /// Advance the running outputs (called once per UI frame).
    pub fn tick(&mut self) {
        self.app.tick();
    }

    // -- state helpers ------------------------------------------------------

    pub fn current_scene(&self) -> String {
        self.state
            .get_string("current_scene")
            .unwrap_or("")
            .to_string()
    }

    pub fn scenes(&self) -> Vec<String> {
        scene_names(&self.state)
    }

    /// Items of the current scene, in draw order (index 0 is the bottom).
    pub fn current_items(&self) -> Vec<Data> {
        let scene = self.current_scene();
        let Some(scenes) = self.state.get_array("scenes") else {
            return Vec::new();
        };
        for v in scenes {
            let Some(o) = as_obj(v) else { continue };
            if o.get_string("name") == Some(scene.as_str()) {
                return o
                    .get_array("items")
                    .map(|a| a.iter().filter_map(as_obj).cloned().collect())
                    .unwrap_or_default();
            }
        }
        Vec::new()
    }

    fn scene_has_audio(&self) -> bool {
        self.current_items().iter().any(|item| {
            item.get_object("caps")
                .and_then(|c| c.get_bool("audio"))
                .unwrap_or(false)
        })
    }

    pub fn transition_info(&self) -> (String, i64) {
        let t = self.state.get_object("transition");
        let id = t
            .and_then(|t| t.get_string("id"))
            .unwrap_or("cut")
            .to_string();
        let ms = t.and_then(|t| t.get_int("duration_ms")).unwrap_or(300);
        (id, ms)
    }

    pub fn output(&self, name: &str) -> Data {
        self.state
            .get_object("outputs")
            .and_then(|o| o.get_object(name))
            .cloned()
            .unwrap_or_default()
    }

    /// Peak level of the selected item's source, smoothed per item.
    fn update_levels(&mut self) {
        if self.last_levels.elapsed().as_millis() < 45 {
            return;
        }
        self.last_levels = Instant::now();
        let scene = self.current_scene();
        let items = self.current_items();
        let mut next = BTreeMap::new();
        for (index, item) in items.iter().enumerate() {
            let audio = item
                .get_object("caps")
                .and_then(|c| c.get_bool("audio"))
                .unwrap_or(false);
            if !audio {
                continue;
            }
            let peak = self.app.item_peak(&scene, index, 1024).clamp(0.0, 2.0);
            let old = self
                .levels
                .get(&(scene.clone(), index))
                .copied()
                .unwrap_or(0.0);
            // Fall fast, rise slow: easy on the eyes.
            let level = if peak > old { old + (peak - old) * 0.6 } else { old * 0.75 };
            next.insert((scene.clone(), index), level);
        }
        self.levels = next;
    }

    // -- input --------------------------------------------------------------

    pub fn mouse_moved(&mut self, x: f64, y: f64) {
        self.cursor = (x.floor() as i32, y.floor() as i32);
        if let Some((scene, index)) = self.drag.clone() {
            self.apply_fader(&scene, index);
        }
    }

    pub fn mouse_up(&mut self) {
        self.pressed = false;
        self.drag = None;
    }

    pub fn mouse_down(&mut self) {
        self.pressed = true;
        let (x, y) = self.cursor;
        let start = if self.dialog_open() {
            self.dialog_hits_start
        } else {
            0
        };
        let mut found: Option<Act> = None;
        for (hx, hy, hw, hh, act) in self.hits[start..].iter().rev() {
            if x >= *hx && x < *hx + *hw && y >= *hy && y < *hy + *hh {
                found = Some(act.clone());
                break;
            }
        }
        if let Some(act) = found {
            self.perform(act);
        }
    }

    pub fn wheel(&mut self, _dy: f32) {
        // Lists fit the window at the supported sizes; nothing to scroll.
    }

    pub fn set_mods(&mut self, mods: Mods) {
        self.mods = mods;
    }

    /// A key was pressed. `key` is the hotkey name (`A`, `F2`, `Space`, ...),
    /// `special` marks editing keys (Enter, Escape, Backspace, ...).
    pub fn key_down(&mut self, key: &str, special: Option<Key>) {
        if self.dialog_open() {
            match special {
                Some(Key::Escape) => self.cancel_dialog(),
                Some(Key::Enter) => self.dialog_ok(),
                Some(Key::Tab) => self.focus_next(),
                Some(Key::Backspace) => self.backspace(),
                _ => {}
            }
            return;
        }
        if self.focus == Focus::TransMs {
            match special {
                Some(Key::Enter) => self.commit_transition_ms(),
                Some(Key::Escape) => self.focus = Focus::None,
                Some(Key::Backspace) => {
                    self.trans_ms_text.pop();
                }
                _ => {}
            }
            return;
        }
        if special.is_some() {
            return;
        }
        let bindings = self
            .state
            .get_object("settings")
            .and_then(|s| s.get_object("hotkeys"))
            .cloned()
            .unwrap_or_default();
        for (action, binding) in bindings.iter() {
            if let Value::String(b) = binding {
                if combo_matches(b, key, self.mods) {
                    self.run_hotkey(action);
                    break;
                }
            }
        }
    }

    /// A printable character was typed.
    pub fn text(&mut self, ch: char) {
        if ch.is_control() {
            return;
        }
        match &mut self.dialog {
            Dialog::None => {
                if self.focus == Focus::TransMs
                    && ch.is_ascii_digit()
                    && self.trans_ms_text.len() < 7
                {
                    self.trans_ms_text.push(ch);
                }
            }
            Dialog::AddScene { name } => {
                if self.focus == Focus::Row(0) {
                    push_limited(name, ch, 80, false);
                }
            }
            Dialog::AddSource { name, .. } => {
                if self.focus == Focus::Row(0) {
                    push_limited(name, ch, 80, false);
                }
            }
            Dialog::Props(p) => {
                if let Focus::Row(i) = self.focus {
                    if let Some(row) = p.rows.get_mut(i) {
                        if matches!(row.kind.as_str(), "int" | "float" | "text" | "path" | "color")
                        {
                            let numeric = matches!(row.kind.as_str(), "int" | "float" | "color");
                            push_limited(&mut row.text, ch, 160, numeric);
                        }
                    }
                }
            }
            Dialog::Transform(t) => {
                if let Focus::Row(i) = self.focus {
                    if let Some(text) = t.fields.get_mut(i) {
                        push_limited(text, ch, 16, true);
                    }
                }
            }
            Dialog::Filters(_) => {}
            Dialog::Settings(s) => match self.focus {
                Focus::SettingsField(i) => {
                    if s.tab == 6 {
                        return;
                    }
                    if let Some(key) = tab_fields(s.tab).get(i) {
                        let key = *key;
                        let numeric = numeric_field(key);
                        if let Some(text) = s.fields.get_mut(key) {
                            push_limited(text, ch, 160, numeric);
                        }
                    }
                }
                Focus::HotkeyField(i) => {
                    if let Some(row) = s.hotkeys.get_mut(i) {
                        push_limited(&mut row.2, ch, 40, false);
                    }
                }
                _ => {}
            },
        }
    }

    fn backspace(&mut self) {
        match &mut self.dialog {
            Dialog::None => {
                if self.focus == Focus::TransMs {
                    self.trans_ms_text.pop();
                }
            }
            Dialog::AddScene { name } => {
                if self.focus == Focus::Row(0) {
                    name.pop();
                }
            }
            Dialog::AddSource { name, .. } => {
                if self.focus == Focus::Row(0) {
                    name.pop();
                }
            }
            Dialog::Props(p) => {
                if let Focus::Row(i) = self.focus {
                    if let Some(row) = p.rows.get_mut(i) {
                        row.text.pop();
                    }
                }
            }
            Dialog::Transform(t) => {
                if let Focus::Row(i) = self.focus {
                    if let Some(text) = t.fields.get_mut(i) {
                        text.pop();
                    }
                }
            }
            Dialog::Filters(_) => {}
            Dialog::Settings(s) => match self.focus {
                Focus::SettingsField(i) => {
                    if s.tab != 6 {
                        if let Some(key) = tab_fields(s.tab).get(i) {
                            if let Some(text) = s.fields.get_mut(*key) {
                                text.pop();
                            }
                        }
                    }
                }
                Focus::HotkeyField(i) => {
                    if let Some(row) = s.hotkeys.get_mut(i) {
                        row.2.pop();
                    }
                }
                _ => {}
            },
        }
    }

    fn focus_next(&mut self) {
        let (count, kind) = match &self.dialog {
            Dialog::None => (0, 0),
            Dialog::AddScene { .. } => (1, 0),
            Dialog::AddSource { .. } => (1, 0),
            Dialog::Props(p) => (p.rows.len(), 0),
            Dialog::Transform(_) => (9, 0),
            Dialog::Filters(_) => (0, 0),
            Dialog::Settings(s) => {
                if s.tab == 6 {
                    (s.hotkeys.len(), 2)
                } else {
                    (tab_fields(s.tab).len(), 1)
                }
            }
        };
        if count == 0 {
            self.focus = Focus::None;
            return;
        }
        let cur = match (kind, self.focus) {
            (0, Focus::Row(i)) => Some(i),
            (1, Focus::SettingsField(i)) => Some(i),
            (2, Focus::HotkeyField(i)) => Some(i),
            _ => None,
        };
        let next = match cur {
            Some(i) => (i + 1) % count,
            None => 0,
        };
        self.focus = match kind {
            1 => Focus::SettingsField(next),
            2 => Focus::HotkeyField(next),
            _ => Focus::Row(next),
        };
    }

    fn focus_field(&mut self, index: usize) {
        self.focus = match &self.dialog {
            Dialog::Settings(s) => {
                if s.tab == 6 {
                    Focus::HotkeyField(index)
                } else {
                    Focus::SettingsField(index)
                }
            }
            _ => Focus::Row(index),
        };
    }

    fn commit_transition_ms(&mut self) {
        let raw = self.trans_ms_text.trim().to_string();
        self.trans_ms_text.clear();
        self.focus = Focus::None;
        let ms: i64 = match raw.parse() {
            Ok(v) => v,
            Err(_) => {
                self.set_error("transition duration must be a whole number of ms".to_string());
                return;
            }
        };
        let (id, _) = self.transition_info();
        self.run_action(data! { "op" => "transition", "id" => id.as_str(), "duration_ms" => ms });
    }

    // -- messages and actions ----------------------------------------------

    fn set_error(&mut self, msg: String) {
        self.message = Some((msg, true, Instant::now()));
    }

    fn set_info(&mut self, msg: String) {
        self.message = Some((msg, false, Instant::now()));
    }

    /// Message text to show, while it is fresh (6 seconds).
    pub fn current_message(&self) -> Option<(&str, bool)> {
        match &self.message {
            Some((text, is_error, at)) if at.elapsed().as_secs() < 6 => {
                Some((text.as_str(), *is_error))
            }
            _ => None,
        }
    }

    fn run_action(&mut self, req: Data) -> bool {
        match self.app.action(&req) {
            Ok(_) => {
                self.refresh();
                true
            }
            Err(e) => {
                self.set_error(e);
                false
            }
        }
    }

    fn apply_fader(&mut self, scene: &str, index: usize) {
        let Some(&(_, fy, _, fh)) = self.fader_rects.get(&(scene.to_string(), index)) else {
            return;
        };
        let rel = ((self.cursor.1 - fy) as f32 / fh.max(1) as f32).clamp(0.0, 1.0);
        // Top of the fader is +6 dB, bottom is silence.
        let volume = if rel >= 0.985 {
            0.0
        } else {
            let db = 6.0 - rel * 66.0;
            (10f32.powf(db / 20.0)).clamp(0.0, 2.0)
        };
        self.run_action(
            data! { "op" => "item_audio", "scene" => scene, "index" => index as i64, "volume" => volume as f64 },
        );
    }

    fn run_hotkey(&mut self, action: &str) {
        match action {
            "toggle_record" => {
                if self.app.output_active("record") {
                    match self.app.action(&data! { "op" => "record_stop" }) {
                        Ok(res) => {
                            let path = res.get_string("path").unwrap_or("").to_string();
                            self.refresh();
                            self.set_info(format!("recording saved: {path}"));
                        }
                        Err(e) => self.set_error(e),
                    }
                } else if let Err(e) = self.app.action(&data! { "op" => "record_start" }) {
                    self.set_error(e);
                } else {
                    self.refresh();
                    self.set_info("recording started".to_string());
                }
            }
            "toggle_stream" => {
                if self.app.output_active("stream") {
                    if let Err(e) = self.app.action(&data! { "op" => "stream_stop" }) {
                        self.set_error(e);
                    } else {
                        self.refresh();
                        self.set_info("streaming stopped".to_string());
                    }
                } else if let Err(e) = self.app.action(&data! { "op" => "stream_start" }) {
                    self.set_error(e);
                } else {
                    self.refresh();
                    self.set_info("streaming started".to_string());
                }
            }
            "toggle_replay" => {
                if self.app.output_active("replay") {
                    if let Err(e) = self.app.action(&data! { "op" => "replay_stop" }) {
                        self.set_error(e);
                    } else {
                        self.refresh();
                        self.set_info("replay buffer stopped".to_string());
                    }
                } else if let Err(e) = self.app.action(&data! { "op" => "replay_start" }) {
                    self.set_error(e);
                } else {
                    self.refresh();
                    self.set_info("replay buffer started".to_string());
                }
            }
            "save_replay" => match self.app.action(&data! { "op" => "replay_save" }) {
                Ok(res) => {
                    let path = res.get_string("path").unwrap_or("").to_string();
                    self.refresh();
                    self.set_info(format!("replay saved: {path}"));
                }
                Err(e) => self.set_error(e),
            },
            other => {
                if let Some(scene) = other.strip_prefix("scene_switch:") {
                    let scene = scene.to_string();
                    if self.run_action(data! { "op" => "scene_switch", "name" => scene.as_str() }) {
                        self.sel_item = None;
                    }
                } else {
                    self.set_error(format!("unknown hotkey action `{other}`"));
                }
            }
        }
    }

    // -- click actions ------------------------------------------------------

    fn perform(&mut self, act: Act) {
        match act {
            Act::None => {
                self.focus = Focus::None;
            }
            Act::SceneSelect(name) => {
                self.sel_item = None;
                self.focus = Focus::None;
                self.run_action(data! { "op" => "scene_switch", "name" => name.as_str() });
            }
            Act::SceneAdd => self.open_add_scene(),
            Act::SceneRemove => {
                let scene = self.current_scene();
                if !scene.is_empty()
                    && self.run_action(data! { "op" => "scene_remove", "name" => scene.as_str() })
                {
                    self.sel_item = None;
                }
            }
            Act::AddSource => self.open_add_source(),
            Act::ItemSelect(index) => {
                self.sel_item = Some(index);
                self.focus = Focus::None;
            }
            Act::ItemVisible(index) => {
                let items = self.current_items();
                if let Some(item) = items.get(index) {
                    let visible = item.get_bool("visible").unwrap_or(true);
                    let scene = self.current_scene();
                    self.run_action(
                        data! { "op" => "item_visible", "scene" => scene.as_str(), "index" => index as i64, "visible" => !visible },
                    );
                }
            }
            Act::ItemRemove => {
                let scene = self.current_scene();
                let name = self
                    .sel_item
                    .and_then(|i| self.current_items().get(i).cloned())
                    .and_then(|item| item.get_string("source").map(str::to_string));
                if let Some(name) = name {
                    let _ = scene;
                    if self.run_action(data! { "op" => "source_remove", "name" => name.as_str() }) {
                        self.sel_item = None;
                    }
                }
            }
            Act::ItemMove(dir) => {
                let scene = self.current_scene();
                let count = self.current_items().len();
                if let Some(sel) = self.sel_item {
                    let target = sel as i64 + dir as i64;
                    if target >= 0 && (target as usize) < count {
                        let target = target as usize;
                        if self.run_action(
                            data! { "op" => "item_move", "scene" => scene.as_str(), "from" => sel as i64, "to" => target as i64 },
                        ) {
                            self.sel_item = Some(target);
                        }
                    }
                }
            }
            Act::ItemProps => {
                if let Some((index, name)) = self.selected_item() {
                    let _ = index;
                    if let Err(e) = self.open_props("source", Some(name), None, None, None) {
                        self.set_error(e);
                    }
                }
            }
            Act::ItemTransform => {
                if let Err(e) = self.open_transform() {
                    self.set_error(e);
                }
            }
            Act::ItemFilters => {
                if let Err(e) = self.open_filters() {
                    self.set_error(e);
                }
            }
            Act::Fader(scene, index) => {
                self.drag = Some((scene.clone(), index));
                self.apply_fader(&scene, index);
            }
            Act::Mute(scene, index) => {
                let muted = self
                    .current_items()
                    .get(index)
                    .and_then(|item| item.get_object("audio"))
                    .and_then(|a| a.get_bool("muted"))
                    .unwrap_or(false);
                self.run_action(
                    data! { "op" => "item_audio", "scene" => scene.as_str(), "index" => index as i64, "muted" => !muted },
                );
            }
            Act::CycleTransition(dir) => {
                let list: Vec<String> = self
                    .state
                    .get_array("transitions")
                    .map(|a| a.iter().map(|v| as_str(v).to_string()).collect())
                    .unwrap_or_default();
                if list.is_empty() {
                    return;
                }
                let (id, ms) = self.transition_info();
                let cur = list.iter().position(|t| *t == id).unwrap_or(0) as i64;
                let next = ((cur + dir as i64).rem_euclid(list.len() as i64)) as usize;
                let next_id = list[next].clone();
                self.run_action(
                    data! { "op" => "transition", "id" => next_id.as_str(), "duration_ms" => ms },
                );
            }
            Act::TransStep(delta) => {
                let (id, ms) = self.transition_info();
                let next = (ms + delta as i64).max(0);
                self.run_action(
                    data! { "op" => "transition", "id" => id.as_str(), "duration_ms" => next },
                );
            }
            Act::TransFieldFocus => {
                let (_, ms) = self.transition_info();
                self.trans_ms_text = ms.to_string();
                self.focus = Focus::TransMs;
            }
            Act::ToggleStream => self.run_hotkey("toggle_stream"),
            Act::ToggleRecord => self.run_hotkey("toggle_record"),
            Act::ToggleReplay => self.run_hotkey("toggle_replay"),
            Act::SaveReplay => self.run_hotkey("save_replay"),
            Act::OpenSettings => self.open_settings(),
            Act::FieldFocus(index) => self.focus_field(index),
            Act::DialogOk => self.dialog_ok(),
            Act::DialogCancel => self.cancel_dialog(),
            Act::DialogTab(tab) => {
                if let Dialog::Settings(s) = &mut self.dialog {
                    s.tab = tab.min(SETTINGS_TABS.len() - 1);
                }
                self.focus = Focus::None;
            }
            Act::DialogSelectType(index) => {
                if let Dialog::AddSource { types, sel, name } = &mut self.dialog {
                    if let Some(t) = types.get(index) {
                        *sel = Some(index);
                        if name.trim().is_empty() {
                            *name = t.clone();
                        }
                    }
                }
            }
            Act::DialogPropToggle(index) => {
                if let Dialog::Props(p) = &mut self.dialog {
                    if let Some(row) = p.rows.get_mut(index) {
                        match row.kind.as_str() {
                            "bool" => {
                                let now = matches!(row.value, Value::Bool(true));
                                row.value = Value::Bool(!now);
                            }
                            "list" => {
                                if !row.items.is_empty() {
                                    let cur = row.items.iter().position(|i| i == as_str(&row.value)).unwrap_or(0);
                                    let next = (cur + 1) % row.items.len();
                                    row.value = Value::String(row.items[next].clone());
                                    row.text = row.items[next].clone();
                                }
                            }
                            _ => {
                                self.focus = Focus::Row(index);
                            }
                        }
                    }
                }
            }
            Act::DialogFilterEdit(index) => {
                if let Dialog::Filters(f) = &self.dialog {
                    if let Some((id, _)) = f.filters.get(index) {
                        let id = id.clone();
                        let scene = Some(f.scene.clone());
                        let item_index = Some(f.index);
                        let filter = Some(index);
                        let title = format!("Filters: {id}");
                        if let Err(e) = self.open_props("filter", Some(title), scene, item_index, filter) {
                            self.set_error(e);
                        }
                    }
                }
            }
            Act::DialogFilterRemove(index) => {
                let (scene, item_index) = match &self.dialog {
                    Dialog::Filters(f) => (f.scene.clone(), f.index),
                    _ => return,
                };
                if self.run_action(
                    data! { "op" => "filter_remove", "scene" => scene.as_str(), "index" => item_index as i64, "filter" => index as i64 },
                ) {
                    self.refresh_filters();
                }
            }
            Act::DialogFilterCycleType(dir) => {
                if let Dialog::Filters(f) = &mut self.dialog {
                    if !f.types.is_empty() {
                        let len = f.types.len() as i64;
                        f.type_index = ((f.type_index as i64 + dir as i64).rem_euclid(len)) as usize;
                    }
                }
            }
            Act::DialogFilterAdd => {
                let (scene, item_index, filter_id) = match &self.dialog {
                    Dialog::Filters(f) => {
                        let Some(id) = f.types.get(f.type_index).cloned() else {
                            return;
                        };
                        (f.scene.clone(), f.index, id)
                    }
                    _ => return,
                };
                if self.run_action(
                    data! { "op" => "filter_add", "scene" => scene.as_str(), "index" => item_index as i64, "filter" => filter_id.as_str() },
                ) {
                    self.refresh_filters();
                }
            }
            Act::DialogHotkeyClear(index) => {
                if let Dialog::Settings(s) = &mut self.dialog {
                    if let Some(row) = s.hotkeys.get_mut(index) {
                        row.2.clear();
                    }
                }
            }
            Act::DialogCollectionLoad => {
                let path = self.settings_field("collection_path");
                let path = path.trim().to_string();
                if path.is_empty() {
                    self.set_error("set a collection file path first".to_string());
                    return;
                }
                self.run_action(data! { "op" => "collection_load", "path" => path.as_str() });
            }
            Act::DialogCollectionSave => {
                let path = self.settings_field("collection_path");
                let path = path.trim().to_string();
                if path.is_empty() {
                    self.set_error("set a collection file path first".to_string());
                    return;
                }
                if let Ok(res) = self.app.action(&data! { "op" => "collection_save", "path" => path.as_str() }) {
                    let n = res.get_int("sources").unwrap_or(0);
                    self.refresh();
                    self.set_info(format!("saved collection: {path} ({n} source(s))"));
                } else {
                    self.set_error(format!("cannot save collection `{path}`"));
                }
            }
        }
    }

    fn settings_field(&self, key: &str) -> String {
        if let Dialog::Settings(s) = &self.dialog {
            s.fields.get(key).cloned().unwrap_or_default()
        } else {
            String::new()
        }
    }

    pub(crate) fn selected_item(&self) -> Option<(usize, String)> {
        let index = self.sel_item?;
        let item = self.current_items().get(index).cloned()?;
        let name = item.get_string("source")?.to_string();
        Some((index, name))
    }

    /// Pick a video item for `--ui-dialog` screenshots: the topmost color
    /// source, else the topmost item.
    fn pick_source_item(&mut self) -> Option<usize> {
        let items = self.current_items();
        if items.is_empty() {
            return None;
        }
        let picked = items
            .iter()
            .rposition(|item| item.get_string("id") == Some("color_source"))
            .unwrap_or(items.len() - 1);
        self.sel_item = Some(picked);
        Some(picked)
    }

    // -- dialogs ------------------------------------------------------------

    fn cancel_dialog(&mut self) {
        self.dialog = Dialog::None;
        self.focus = Focus::None;
        self.message = None;
    }

    fn open_add_scene(&mut self) {
        self.dialog = Dialog::AddScene {
            name: String::new(),
        };
        self.focus = Focus::Row(0);
        self.message = None;
    }

    fn open_add_source(&mut self) {
        let types: Vec<String> = self
            .state
            .get_array("source_types")
            .map(|a| a.iter().map(|v| as_str(v).to_string()).collect())
            .unwrap_or_default();
        self.dialog = Dialog::AddSource {
            types,
            sel: None,
            name: String::new(),
        };
        self.focus = Focus::Row(0);
        self.message = None;
    }

    fn open_settings(&mut self) {
        let mut fields = BTreeMap::new();
        let settings = self
            .state
            .get_object("settings")
            .cloned()
            .unwrap_or_default();
        let val_to_string = |v: &Value| -> String {
            match v {
                Value::String(s) => s.clone(),
                Value::Int(i) => i.to_string(),
                Value::Float(f) => fmt_float(*f),
                Value::Bool(b) => b.to_string(),
                _ => String::new(),
            }
        };
        let sections: [(&str, &[&str]); 5] = [
            ("video", &["width", "height", "fps"]),
            ("audio", &["sample_rate", "channels"]),
            ("record", &["dir", "codec", "preset", "crf", "audio_bitrate"]),
            ("replay", &["length_ms"]),
            (
                "stream",
                &[
                    "service",
                    "server",
                    "stream_key",
                    "username",
                    "password",
                    "url",
                    "video_bitrate",
                    "audio_bitrate",
                ],
            ),
        ];
        for (section, keys) in sections {
            let obj = settings.get_object(section).cloned().unwrap_or_default();
            for key in keys {
                let value = obj.get(key).map(val_to_string).unwrap_or_default();
                fields.insert(format!("{section}.{key}"), value);
            }
        }
        let transition = self.state.get_object("transition").cloned().unwrap_or_default();
        fields.insert(
            "trans.id".to_string(),
            transition.get_string("id").unwrap_or("cut").to_string(),
        );
        fields.insert(
            "trans.duration_ms".to_string(),
            transition.get_int("duration_ms").unwrap_or(300).to_string(),
        );
        fields.insert(
            "collection_path".to_string(),
            self.state
                .get_string("collection_path")
                .unwrap_or("")
                .to_string(),
        );
        let mut hotkeys = Vec::new();
        let bindings = settings.get_object("hotkeys").cloned().unwrap_or_default();
        if let Some(list) = self.state.get_array("hotkeys").map(|a| a.to_vec()) {
            for value in list {
                let Some(o) = as_obj(&value) else { continue };
                let id = o.get_string("id").unwrap_or("");
                let action = hotkey_action(id);
                let label = o.get_string("name").unwrap_or(&action).to_string();
                let binding = bindings.get_string(&action).unwrap_or("").to_string();
                hotkeys.push((action, label, binding));
            }
        }
        self.dialog = Dialog::Settings(SettingsState {
            tab: 0,
            fields,
            hotkeys,
        });
        self.focus = Focus::None;
        self.message = None;
    }

    /// Open the properties dialog for a source or filter.
    pub fn open_props(
        &mut self,
        kind: &str,
        name: Option<String>,
        scene: Option<String>,
        index: Option<usize>,
        filter: Option<usize>,
    ) -> Result<()> {
        let props = self.app.properties(
            kind,
            name.as_deref(),
            scene.as_deref(),
            index,
            filter,
        )?;
        let values = props.get_object("values").cloned().unwrap_or_default();
        let mut rows = Vec::new();
        if let Some(list) = props.get_array("properties") {
            for value in list {
                let Some(o) = as_obj(value) else { continue };
                let prop_name = o.get_string("name").unwrap_or("").to_string();
                let prop_kind = o.get_string("kind").unwrap_or("text").to_string();
                let current = values
                    .get(&prop_name)
                    .cloned()
                    .or_else(|| o.get("value").cloned())
                    .unwrap_or(Value::None);
                let items: Vec<String> = o
                    .get_array("items")
                    .map(|a| a.iter().map(|v| as_str(v).to_string()).collect())
                    .unwrap_or_default();
                let text = match prop_kind.as_str() {
                    "bool" | "button" => String::new(),
                    "int" => match &current {
                        Value::Int(v) => v.to_string(),
                        Value::Float(v) => fmt_float(*v),
                        _ => String::new(),
                    },
                    "float" => match &current {
                        Value::Float(v) => fmt_float(*v),
                        Value::Int(v) => v.to_string(),
                        _ => String::new(),
                    },
                    "color" => match &current {
                        Value::Int(v) => format!("{:08X}", *v as u32),
                        _ => "FFFFFFFF".to_string(),
                    },
                    _ => match &current {
                        Value::String(s) => s.clone(),
                        _ => String::new(),
                    },
                };
                rows.push(PropRow {
                    name: prop_name,
                    description: o.get_string("description").unwrap_or("").to_string(),
                    kind: prop_kind,
                    value: current,
                    items,
                    text,
                });
            }
        }
        let title = if kind == "source" {
            format!("Properties: {}", name.clone().unwrap_or_default())
        } else {
            name.clone().unwrap_or_else(|| "Filter".to_string())
        };
        self.dialog = Dialog::Props(PropsState {
            title,
            kind: kind.to_string(),
            name,
            scene,
            index,
            filter,
            rows,
        });
        self.focus = Focus::None;
        self.message = None;
        Ok(())
    }

    fn open_transform(&mut self) -> Result<()> {
        let (index, source) = self
            .selected_item()
            .ok_or("select a source first")?;
        let scene = self.current_scene();
        let item = self
            .current_items()
            .get(index)
            .cloned()
            .ok_or("no scene item selected")?;
        let t = item.get_object("transform").cloned().unwrap_or_default();
        let crop = t.get_object("crop").cloned().unwrap_or_default();
        let fields = [
            fmt_float(t.get_float("x").unwrap_or(0.0)),
            fmt_float(t.get_float("y").unwrap_or(0.0)),
            fmt_float(t.get_float("scale_x").unwrap_or(1.0)),
            fmt_float(t.get_float("scale_y").unwrap_or(1.0)),
            fmt_float(t.get_float("rotation").unwrap_or(0.0)),
            crop.get_int("left").unwrap_or(0).to_string(),
            crop.get_int("top").unwrap_or(0).to_string(),
            crop.get_int("right").unwrap_or(0).to_string(),
            crop.get_int("bottom").unwrap_or(0).to_string(),
        ];
        self.dialog = Dialog::Transform(TransformState {
            scene,
            index,
            source,
            fields,
        });
        self.focus = Focus::None;
        self.message = None;
        Ok(())
    }

    fn open_filters(&mut self) -> Result<()> {
        let (index, source) = self
            .selected_item()
            .ok_or("select a source first")?;
        let scene = self.current_scene();
        let types: Vec<String> = self
            .state
            .get_array("filter_types")
            .map(|a| a.iter().map(|v| as_str(v).to_string()).collect())
            .unwrap_or_default();
        self.dialog = Dialog::Filters(FiltersState {
            scene,
            index,
            source,
            filters: Vec::new(),
            types,
            type_index: 0,
        });
        self.refresh_filters();
        self.focus = Focus::None;
        self.message = None;
        Ok(())
    }

    /// Re-read the filter list of the item shown in the filters dialog.
    fn refresh_filters(&mut self) {
        let (scene, index) = match &self.dialog {
            Dialog::Filters(f) => (f.scene.clone(), f.index),
            _ => return,
        };
        let filters: Vec<(String, Data)> = self
            .current_items()
            .get(index)
            .and_then(|item| item.get_array("filters").map(|a| a.to_vec()))
            .map(|list| {
                list.iter()
                    .filter_map(|v| {
                        let o = as_obj(v)?;
                        let id = o.get_string("id")?.to_string();
                        let settings = o.get_object("settings").cloned().unwrap_or_default();
                        Some((id, settings))
                    })
                    .collect()
            })
            .unwrap_or_default();
        if let Dialog::Filters(f) = &mut self.dialog {
            if f.scene == scene && f.index == index {
                f.filters = filters;
            }
        }
    }

    /// Apply the open dialog (OK / Enter).
    pub fn dialog_ok(&mut self) {
        let dlg = std::mem::replace(&mut self.dialog, Dialog::None);
        self.focus = Focus::None;
        match dlg {
            Dialog::None => {}
            Dialog::AddScene { name } => {
                let trimmed = name.trim().to_string();
                if trimmed.is_empty() {
                    self.set_error("scene name is required".to_string());
                    self.dialog = Dialog::AddScene { name };
                    self.focus = Focus::Row(0);
                    return;
                }
                if !self.run_action(data! { "op" => "scene_add", "name" => trimmed.as_str() }) {
                    self.dialog = Dialog::AddScene { name };
                    self.focus = Focus::Row(0);
                }
            }
            Dialog::AddSource { types, sel, name } => {
                let trimmed = name.trim().to_string();
                let Some(sel) = sel else {
                    self.set_error("select a source type".to_string());
                    self.dialog = Dialog::AddSource { types, sel, name };
                    return;
                };
                if trimmed.is_empty() {
                    self.set_error("source name is required".to_string());
                    self.dialog = Dialog::AddSource {
                        types,
                        sel: Some(sel),
                        name,
                    };
                    self.focus = Focus::Row(0);
                    return;
                }
                let Some(type_id) = types.get(sel).cloned() else {
                    self.set_error("select a source type".to_string());
                    self.dialog = Dialog::AddSource {
                        types,
                        sel: Some(sel),
                        name,
                    };
                    return;
                };
                let scene = self.current_scene();
                let created = self.run_action(
                    data! { "op" => "source_add", "type" => type_id.as_str(), "name" => trimmed.as_str() },
                );
                if !created {
                    self.dialog = Dialog::AddSource {
                        types,
                        sel: Some(sel),
                        name,
                    };
                    self.focus = Focus::Row(0);
                    return;
                }
                if !scene.is_empty() {
                    let _ = self.run_action(
                        data! { "op" => "item_add", "scene" => scene.as_str(), "source" => trimmed.as_str() },
                    );
                }
            }
            Dialog::Props(p) => {
                let patch = match self.props_patch(&p) {
                    Ok(patch) => patch,
                    Err(e) => {
                        self.set_error(e);
                        self.dialog = Dialog::Props(p);
                        return;
                    }
                };
                let req = match p.kind.as_str() {
                    "source" => data! {
                        "op" => "source_update",
                        "name" => p.name.clone().unwrap_or_default().as_str(),
                        "settings" => Value::Object(patch),
                    },
                    _ => data! {
                        "op" => "filter_update",
                        "scene" => p.scene.clone().unwrap_or_default().as_str(),
                        "index" => p.index.unwrap_or(0) as i64,
                        "filter" => p.filter.unwrap_or(0) as i64,
                        "settings" => Value::Object(patch),
                    },
                };
                if !self.run_action(req) {
                    self.dialog = Dialog::Props(p);
                }
            }
            Dialog::Transform(t) => {
                let parsed = match parse_transform(&t) {
                    Ok(v) => v,
                    Err(e) => {
                        self.set_error(e);
                        self.dialog = Dialog::Transform(t);
                        return;
                    }
                };
                let req = data! {
                    "op" => "item_transform",
                    "scene" => t.scene.as_str(),
                    "index" => t.index as i64,
                    "x" => parsed[0],
                    "y" => parsed[1],
                    "scale_x" => parsed[2],
                    "scale_y" => parsed[3],
                    "rotation" => parsed[4],
                    "crop_left" => parsed[5],
                    "crop_top" => parsed[6],
                    "crop_right" => parsed[7],
                    "crop_bottom" => parsed[8],
                };
                if !self.run_action(req) {
                    self.dialog = Dialog::Transform(t);
                }
            }
            Dialog::Filters(f) => {
                self.dialog = Dialog::Filters(f);
            }
            Dialog::Settings(s) => {
                let requests = match build_settings_requests(&s) {
                    Ok(r) => r,
                    Err(e) => {
                        self.set_error(e);
                        self.dialog = Dialog::Settings(s);
                        return;
                    }
                };
                let mut failed = false;
                for req in requests {
                    if let Err(e) = self.app.action(&req) {
                        self.set_error(e);
                        failed = true;
                        break;
                    }
                }
                if failed {
                    self.dialog = Dialog::Settings(s);
                } else {
                    self.refresh();
                }
            }
        }
    }

    fn props_patch(&self, p: &PropsState) -> Result<Data> {
        let mut patch = Data::new();
        for row in &p.rows {
            let value = match row.kind.as_str() {
                "bool" | "list" | "button" => row.value.clone(),
                "int" => {
                    let v = row
                        .text
                        .trim()
                        .parse::<i64>()
                        .map_err(|_| format!("`{}` must be a whole number", row.description))?;
                    Value::Int(v)
                }
                "float" => {
                    let v = row
                        .text
                        .trim()
                        .parse::<f64>()
                        .map_err(|_| format!("`{}` must be a number", row.description))?;
                    Value::Float(v)
                }
                "color" => {
                    let raw = row.text.trim().trim_start_matches("0x").trim_start_matches('#');
                    let v = u32::from_str_radix(raw, 16)
                        .map_err(|_| format!("`{}` must be 8 hex digits (RRGGBBAA)", row.description))?;
                    Value::Int(v as i64)
                }
                _ => Value::String(row.text.clone()),
            };
            patch.set(&row.name, value);
        }
        Ok(patch)
    }

    /// Open a dialog by name (for `obs ui --screenshot --ui-dialog NAME`).
    pub fn debug_open_dialog(&mut self, name: &str) -> Result<()> {
        match name {
            "settings" => {
                self.open_settings();
                Ok(())
            }
            "addscene" => {
                self.open_add_scene();
                Ok(())
            }
            "addsource" => {
                self.open_add_source();
                Ok(())
            }
            "props" => {
                let index = self.pick_source_item().ok_or("no scene item for props")?;
                let item = self.current_items().remove(index);
                let source = item.get_string("source").unwrap_or("").to_string();
                self.open_props("source", Some(source), None, None, None)
            }
            "transform" => {
                self.pick_source_item().ok_or("no scene item for transform")?;
                self.open_transform()
            }
            "filters" => {
                self.pick_source_item().ok_or("no scene item for filters")?;
                self.open_filters()
            }
            other => Err(format!("unknown dialog `{other}`")),
        }
    }
}

/// Push one typed character into a text field, limited in length. Numeric
/// fields accept digits, a leading minus and a decimal point.
fn push_limited(text: &mut String, ch: char, max: usize, numeric: bool) {
    if text.chars().count() >= max {
        return;
    }
    if numeric && !(ch.is_ascii_digit() || ch == '-' || ch == '.') {
        return;
    }
    text.push(ch);
}

/// Hotkey action name for a registered hotkey id (`ui.toggle_record` →
/// `toggle_record`, `ui.switch_scene:X` → `scene_switch:X`).
pub fn hotkey_action(id: &str) -> String {
    if let Some(rest) = id.strip_prefix("ui.switch_scene:") {
        format!("scene_switch:{rest}")
    } else if let Some(rest) = id.strip_prefix("ui.") {
        rest.to_string()
    } else {
        id.to_string()
    }
}

/// True when the combo `binding` (for example `Ctrl+R` or `F2`) matches the
/// pressed key name and the held modifiers.
pub fn combo_matches(binding: &str, key: &str, mods: Mods) -> bool {
    let binding = binding.trim();
    if binding.is_empty() {
        return false;
    }
    let parts: Vec<&str> = binding
        .split('+')
        .map(str::trim)
        .filter(|p| !p.is_empty())
        .collect();
    let Some((key_part, mod_parts)) = parts.split_last() else {
        return false;
    };
    if !key_part.eq_ignore_ascii_case(key) {
        return false;
    }
    let mut want = Mods::default();
    for part in mod_parts {
        match part.to_ascii_lowercase().as_str() {
            "ctrl" | "control" => want.ctrl = true,
            "alt" => want.alt = true,
            "shift" => want.shift = true,
            "meta" | "super" | "win" => want.meta = true,
            _ => return false,
        }
    }
    want == mods
}

/// Parse the nine transform fields: x, y, scale_x, scale_y, rotation (floats)
/// and the four crops (whole numbers).
fn parse_transform(t: &TransformState) -> Result<[f64; 9]> {
    let labels = [
        "X", "Y", "Scale X", "Scale Y", "Rotation", "Crop left", "Crop top", "Crop right",
        "Crop bottom",
    ];
    let mut out = [0.0f64; 9];
    for (i, text) in t.fields.iter().enumerate() {
        let raw = text.trim();
        if i < 5 {
            let v: f64 = raw
                .parse()
                .map_err(|_| format!("`{}` must be a number", labels[i]))?;
            if !v.is_finite() {
                return Err(format!("`{}` must be a number", labels[i]));
            }
            out[i] = v;
        } else {
            let v: i64 = raw
                .parse()
                .map_err(|_| format!("`{}` must be a whole number", labels[i]))?;
            out[i] = v as f64;
        }
    }
    Ok(out)
}

/// Build the action requests for the settings dialog: one `settings_update`
/// with the whole patch, then `transition` with the chosen transition.
pub fn build_settings_requests(s: &SettingsState) -> Result<Vec<Data>> {
    let field = |key: &str| -> String { s.fields.get(key).cloned().unwrap_or_default() };
    let int_field = |key: &str| -> Result<i64> {
        let raw = field(key);
        raw.trim()
            .parse::<i64>()
            .map_err(|_| format!("`{}` must be a whole number", field_label(key)))
    };
    let str_field = |key: &str| field(key).trim().to_string();

    let mut video = Data::new();
    video.set("width", int_field("video.width")?);
    video.set("height", int_field("video.height")?);
    video.set("fps", int_field("video.fps")?);

    let mut audio = Data::new();
    audio.set("sample_rate", int_field("audio.sample_rate")?);
    audio.set("channels", int_field("audio.channels")?);

    let mut record = Data::new();
    record.set("dir", str_field("record.dir"));
    record.set("codec", str_field("record.codec"));
    record.set("preset", str_field("record.preset"));
    record.set("crf", int_field("record.crf")?);
    record.set("audio_bitrate", str_field("record.audio_bitrate"));

    let mut replay = Data::new();
    replay.set("length_ms", int_field("replay.length_ms")?);

    let mut stream = Data::new();
    stream.set("service", str_field("stream.service"));
    stream.set("server", str_field("stream.server"));
    stream.set("stream_key", str_field("stream.stream_key"));
    stream.set("username", str_field("stream.username"));
    stream.set("password", str_field("stream.password"));
    stream.set("url", str_field("stream.url"));
    stream.set("video_bitrate", str_field("stream.video_bitrate"));
    stream.set("audio_bitrate", str_field("stream.audio_bitrate"));

    let mut hotkeys = Data::new();
    for (action, _, binding) in &s.hotkeys {
        hotkeys.set(action, binding.trim());
    }

    let mut patch = Data::new();
    patch.set("video", Value::Object(video));
    patch.set("audio", Value::Object(audio));
    patch.set("record", Value::Object(record));
    patch.set("replay", Value::Object(replay));
    patch.set("stream", Value::Object(stream));
    patch.set("hotkeys", Value::Object(hotkeys));
    patch.set("collection_path", str_field("collection_path"));

    let id = str_field("trans.id");
    if id.is_empty() {
        return Err("the transition id is required (cut, fade or stinger)".to_string());
    }
    let duration = int_field("trans.duration_ms")?;
    if duration < 0 {
        return Err("transition duration must be 0 or higher".to_string());
    }

    Ok(vec![
        data! { "op" => "settings_update", "patch" => Value::Object(patch) },
        data! { "op" => "transition", "id" => id.as_str(), "duration_ms" => duration },
    ])
}
