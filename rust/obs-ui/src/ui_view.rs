//! Drawing code for the native UI: the layout and dialogs of OBS Studio
//! (default "Yami" theme) drawn into the software framebuffer.
//!
//! Everything is drawn into `Ui::fb` and every clickable rectangle is
//! pushed into `Ui::hits` (see `ui.rs` for input handling).

use crate::fb::*;
use crate::ui::*;
use obs_core::Value;

// -- pixel icons ('#' = foreground pixel, '.' = transparent) ----------------

const IC_PLUS: &[&str] = &[
    "......#......",
    "......#......",
    "......#......",
    "#############",
    "#############",
    "......#......",
    "......#......",
    "......#......",
];
const IC_TRASH: &[&str] = &[
    ".....#####...",
    "..###########",
    "..###########",
    "...#.......#.",
    "...#.#.#.#.#.",
    "...#.#.#.#.#.",
    "...#.#.#.#.#.",
    "...#.#.#.#.#.",
    "...#.#.#.#.#.",
    "...#.......#.",
    "....#.....#..",
    ".....#...#...",
];
const IC_GEAR: &[&str] = &[
    ".....###.....",
    "...#######...",
    "..#########..",
    ".###.....###.",
    ".##.......##.",
    "###.......###",
    "###.......###",
    "###.......###",
    ".##.......##.",
    ".###.....###.",
    "..#########..",
    "...#######...",
    ".....###.....",
];
const IC_FILTER: &[&str] = &[
    "#############",
    "#############",
    ".###########.",
    "..#########..",
    "...#######...",
    "....#####....",
    ".....###.....",
    ".....###.....",
    ".....###.....",
    ".....###.....",
    ".....###.....",
];
const IC_CHEV_DOWN: &[&str] = &[
    "#############",
    ".###########.",
    "..#########..",
    "...#######...",
    "....#####....",
    ".....###.....",
    "......#......",
];
const IC_UP_SMALL: &[&str] = &[
    "....#....",
    "...###...",
    "..#####..",
    ".#######.",
    "#########",
];
const IC_DOWN_SMALL: &[&str] = &[
    "#########",
    ".#######.",
    "..#####..",
    "...###...",
    "....#....",
];
const IC_CHEV_LEFT: &[&str] = &[
    "#......",
    "##.....",
    "###....",
    "####...",
    "#####..",
    "####...",
    "###....",
    "##.....",
    "#......",
];
const IC_CHEV_RIGHT: &[&str] = &[
    "......#",
    ".....##",
    "....###",
    "...####",
    "..#####",
    "...####",
    "....###",
    ".....##",
    "......#",
];
const IC_EYE: &[&str] = &[
    ".............",
    "....#####....",
    "..##.....##..",
    ".#...###...#.",
    "#...#####...#",
    ".#...###...#.",
    "..##.....##..",
    "....#####....",
    ".............",
];
const IC_LOCK: &[&str] = &[
    "...#####...",
    "..#.....#..",
    "..#.....#..",
    "..#.....#..",
    "..#######..",
    "###########",
    "###########",
    "###..#..###",
    "###..#..###",
    "###########",
    "###########",
];
const IC_SPEAKER: &[&str] = &[
    "....#.......",
    "...##...#...",
    "..###..#.#..",
    "#####.#...#.",
    "#####.#...#.",
    "#####.#...#.",
    "#####.#...#.",
    "..###..#.#..",
    "...##...#...",
    "....#.......",
];
const IC_SPEAKER_MUTED: &[&str] = &[
    "....#.......",
    "...##.......",
    "..###.#...#.",
    "#####..#.#..",
    "#####..#....",
    "#####..#.#..",
    "..###.#...#.",
    "...##.......",
    "....#.......",
];
const IC_MONITOR: &[&str] = &[
    "############",
    "#..........#",
    "#..........#",
    "#..........#",
    "#..........#",
    "#..........#",
    "#..........#",
    "#..........#",
    "############",
];
const IC_TRANSFORM: &[&str] = &[
    "......#......",
    ".....###.....",
    "....#####....",
    "...#..#..#...",
    "..##..#..##..",
    "###...#...###",
    "..##..#..##..",
    "...#..#..#...",
    "....#####....",
    ".....###.....",
    "......#......",
];

/// Width and height of an icon pattern.
fn icon_size(pattern: &[&str]) -> (i32, i32) {
    let w = pattern.first().map(|r| r.chars().count()).unwrap_or(0) as i32;
    (w, pattern.len() as i32)
}

/// Fit a `vw x vh` video inside `area_w x area_h`; never upscale.
fn fit_video(area_w: i64, area_h: i64, vw: i64, vh: i64) -> (i64, i64) {
    let mut dw = area_w.min(area_h * vw / vh).min(vw).max(1);
    let mut dh = (dw * vh / vw).max(1);
    if dh > area_h {
        dh = area_h.max(1);
        dw = (dh * vw / vh).max(1);
    }
    (dw, dh)
}

impl Ui {
    /// Draw the whole window (base layout plus the open dialog).
    pub fn draw_all(&mut self) {
        let (w, h) = (self.fb.w as i32, self.fb.h as i32);
        self.fb.fill(0, 0, w, h, BG);
        self.fader_rects.clear();

        let menu_h = 26;
        let status_h = 24;
        let pad = 4;
        let gap = 4;
        self.draw_menubar(0, 0, w, menu_h);

        let body_y = menu_h + pad;
        let status_y = h - status_h;
        let avail_h = (status_y - pad - body_y).max(160);
        let left_w = ((w as f32 * 0.185) as i32).clamp(200, 280);
        let scenes_h = ((avail_h - gap) * 42 / 100).max(110);
        let left_x = pad;
        self.draw_scenes(left_x, body_y, left_w, scenes_h);
        self.draw_sources(
            left_x,
            body_y + scenes_h + gap,
            left_w,
            avail_h - scenes_h - gap,
        );

        let main_x = left_x + left_w + gap;
        let main_w = (w - main_x - pad).max(100);
        let bottom_h = ((h as f32 * 0.34) as i32)
            .clamp(200, 280)
            .min((avail_h - 200).max(120));
        let top_y = body_y;
        let top_h = (avail_h - bottom_h - gap).max(80);
        let zoom_h = 22;
        let context_h = 32;
        let preview_h = (top_h - zoom_h - context_h).max(60);
        self.draw_preview(main_x, top_y, main_w, preview_h);
        let (vw, vh) = self.video_dims();
        let (dw, _) = fit_video(
            (main_w - 12).max(1) as i64,
            (preview_h - 12).max(1) as i64,
            vw,
            vh,
        );
        let pct = ((dw.min(vw)) * 100 + vw / 2) / vw;
        self.draw_zoombar(main_x, top_y + preview_h, main_w, zoom_h, pct);
        self.draw_context(main_x, top_y + preview_h + zoom_h, main_w, context_h);
        let bottom_y = top_y + top_h + gap;
        self.draw_bottom(main_x, bottom_y, main_w, bottom_h);
        self.draw_status(0, status_y, w, status_h);

        if self.dialog_open() {
            self.dialog_hits_start = self.hits.len();
            self.push_hit(0, 0, w, h, Act::None);
            self.draw_dialog(w, h);
        } else {
            self.draw_message(main_x, top_y + preview_h - 34, main_w);
        }
    }

    // -- small drawing helpers ---------------------------------------------

    pub(crate) fn push_hit(&mut self, x: i32, y: i32, w: i32, h: i32, act: Act) {
        if w > 0 && h > 0 {
            self.hits.push((x, y, w, h, act));
        }
    }

    pub(crate) fn hover(&self, x: i32, y: i32, w: i32, h: i32) -> bool {
        let (cx, cy) = self.cursor;
        cx >= x && cx < x + w && cy >= y && cy < y + h
    }

    /// Draw a pixel icon with its top-left corner at `(x, y)`.
    pub(crate) fn icon(&mut self, x: i32, y: i32, pattern: &[&str], color: u32) {
        for (r, row) in pattern.iter().enumerate() {
            for (c, ch) in row.chars().enumerate() {
                if ch == '#' {
                    self.fb.fill(x + c as i32, y + r as i32, 1, 1, color);
                }
            }
        }
    }

    /// Draw a pixel icon centered in a rectangle.
    pub(crate) fn icon_center(
        &mut self,
        x: i32,
        y: i32,
        w: i32,
        h: i32,
        pattern: &[&str],
        color: u32,
    ) {
        let (iw, ih) = icon_size(pattern);
        self.icon(x + (w - iw) / 2, y + (h - ih) / 2, pattern, color);
    }

    /// Rounded box with a 1px border and corner radius `r`.
    pub(crate) fn round_box(
        &mut self,
        x: i32,
        y: i32,
        w: i32,
        h: i32,
        r: i32,
        face: u32,
        border: u32,
    ) {
        self.fb.fill_round(x, y, w, h, r, border);
        if w > 2 && h > 2 {
            self.fb.fill_round(x + 1, y + 1, w - 2, h - 2, (r - 1).max(0), face);
        }
    }

    /// Flat toolbar icon button (used in the Scenes and Sources docks).
    pub(crate) fn icon_button(
        &mut self,
        x: i32,
        y: i32,
        w: i32,
        h: i32,
        pattern: &[&str],
        enabled: bool,
        act: Act,
    ) {
        let hot = enabled && self.hover(x, y, w, h);
        if hot {
            self.round_box(x, y, w, h, 4, BTN, INPUT_BORDER);
        }
        let color = if enabled { TEXT } else { DISABLED };
        self.icon_center(x, y, w, h, pattern, color);
        if enabled {
            self.push_hit(x, y, w, h, act);
        }
    }

    /// Button with an icon and a label (used in the source context bar).
    pub(crate) fn icon_text_button(
        &mut self,
        x: i32,
        y: i32,
        w: i32,
        h: i32,
        pattern: &[&str],
        label: &str,
        enabled: bool,
        act: Act,
    ) {
        let hot = enabled && self.hover(x, y, w, h);
        let face = if !enabled {
            BTN_OFF
        } else if hot {
            BTN_HI
        } else {
            BTN
        };
        let border = if !enabled {
            BTN_OFF
        } else if hot {
            INPUT_BORDER
        } else {
            BTN
        };
        self.round_box(x, y, w, h, 4, face, border);
        let tc = if enabled { TEXT } else { DISABLED };
        let (_, ih) = icon_size(pattern);
        self.icon(x + 10, y + (h - ih) / 2, pattern, tc);
        self.fb
            .text(x + 10 + 13 + 6, y + (h - 18) / 2, label, tc, 2);
        if enabled {
            self.push_hit(x, y, w, h, act);
        }
    }

    /// Large button with a label at font scale 2 (dialogs).
    pub(crate) fn button_lg(
        &mut self,
        x: i32,
        y: i32,
        w: i32,
        h: i32,
        label: &str,
        enabled: bool,
        act: Act,
    ) {
        let hot = enabled && self.hover(x, y, w, h);
        let face = if !enabled {
            BTN_OFF
        } else if hot {
            BTN_HI
        } else {
            BTN
        };
        let border = if !enabled {
            BTN_OFF
        } else if hot {
            INPUT_BORDER
        } else {
            BTN
        };
        self.round_box(x, y, w, h, 4, face, border);
        let tc = if enabled { TEXT } else { DISABLED };
        self.fb
            .text_center(x, y + (h - 18) / 2, w, label, tc, 2);
        if enabled {
            self.push_hit(x, y, w, h, act);
        }
    }

    /// Control dock button; an active output turns blue like in OBS.
    pub(crate) fn control_button(
        &mut self,
        x: i32,
        y: i32,
        w: i32,
        h: i32,
        label: &str,
        enabled: bool,
        active: bool,
        act: Act,
    ) {
        let hot = enabled && self.hover(x, y, w, h);
        let face = if !enabled {
            BTN_OFF
        } else if active {
            if hot {
                ROW_SEL_HI
            } else {
                BTN_ACTIVE
            }
        } else if hot {
            BTN_HI
        } else {
            BTN
        };
        let border = if !enabled {
            BTN_OFF
        } else if active {
            ROW_SEL_HI
        } else if hot {
            INPUT_BORDER
        } else {
            BTN
        };
        self.round_box(x, y, w, h, 4, face, border);
        let tc = if enabled { TEXT } else { DISABLED };
        self.fb.text_center(x, y + (h - 18) / 2, w, label, tc, 2);
        if enabled {
            self.push_hit(x, y, w, h, act);
        }
    }

    /// Dock panel with a title bar (grey5 with rounded top corners).
    pub(crate) fn dock(&mut self, x: i32, y: i32, w: i32, h: i32, title: &str) {
        self.fb.fill_round(x, y, w, h, 4, LINE);
        self.fb.fill_round(x + 1, y + 1, w - 2, h - 2, 3, PANEL);
        self.fb.fill_round(x + 1, y + 1, w - 2, 28, 3, PANEL_TITLE);
        self.fb.fill(x + 4, y + 14, w - 8, 15, PANEL_TITLE);
                    self.fb.text_clip(x + 10, y + 5, title, TEXT, 2, x + w - 30);
        // Small pop-out dock icon at the right of the title bar.
        let ix = x + w - 22;
        self.fb.frame(ix + 4, y + 8, 9, 9, MUTED);
        self.fb.fill(ix + 2, y + 10, 9, 9, PANEL_TITLE);
        self.fb.frame(ix + 2, y + 10, 9, 9, MUTED);
    }

    /// Single-line rounded text input with focus ring and cursor.
    pub(crate) fn field(&mut self, x: i32, y: i32, w: i32, h: i32, text: &str, focused: bool) {
        let hot = self.hover(x, y, w, h);
        let face = if focused || hot { INPUT_FOCUS } else { INPUT };
        let border = if focused { ACCENT } else { INPUT_BORDER };
        self.round_box(x, y, w, h, 4, face, border);
        let fit = ((w - 16).max(6) / 12) as usize;
        let count = text.chars().count();
        let shown: String = if count > fit {
            text.chars().skip(count - fit).collect()
        } else {
            text.to_string()
        };
        let color = if text.is_empty() && !focused {
            DISABLED
        } else {
            TEXT
        };
        let ty = y + (h - 18).max(0) / 2;
        self.fb
            .text_clip(x + 8, ty, &shown, color, 2, x + w - 6);
        if focused {
            let tx = x + 8 + Fb::text_w(&shown, 2);
            if tx + 4 < x + w - 2 {
                self.fb.fill(tx + 2, ty, 2, 14, TEXT);
            }
        }
    }

    // -- top menu bar -------------------------------------------------------

    fn draw_menubar(&mut self, x: i32, y: i32, w: i32, h: i32) {
        self.fb.fill(x, y, w, h, BG);
        let items = [
            "File",
            "Edit",
            "View",
            "Docks",
            "Profile",
            "Scene Collection",
            "Tools",
            "Help",
        ];
        let mut tx = x + 12;
        let ty = y + (h - 18) / 2;
        for item in items {
            self.fb.text_clip(tx, ty, item, TEXT, 2, x + w - 8);
            tx += Fb::text_w(item, 2) + 14;
        }
    }

    // -- left docks ---------------------------------------------------------

    fn draw_scenes(&mut self, x: i32, y: i32, w: i32, h: i32) {
        self.dock(x, y, w, h, "Scenes");
        let list_y = y + 29;
        let list_h = h - 29 - 30;
        let current = self.current_scene();
        let scenes = self.scenes();
        let row_h = 26;
        let rows = (list_h - 4).max(0) / row_h;
        for (i, name) in scenes.iter().enumerate() {
            if i >= rows as usize {
                break;
            }
            let ry = list_y + 2 + i as i32 * row_h;
            let rw = w - 6;
            let selected = *name == current;
            let hot = self.hover(x + 3, ry, rw, row_h - 1);
            if selected {
                self.round_box(x + 3, ry, rw, row_h - 1, 4, ROW_SEL, ROW_SEL_HI);
            } else if hot {
                self.fb.fill_round(x + 3, ry, rw, row_h - 1, 4, ROW_HI);
            }
            self.fb
                .text_clip(x + 12, ry + 4, name, TEXT, 2, x + w - 10);
            self.push_hit(
                x + 3,
                ry,
                rw,
                row_h - 1,
                Act::SceneSelect(name.clone()),
            );
        }
        // Bottom toolbar: add / remove scene (flat icon buttons).
        let ty = y + h - 28;
        let mut bx = x + 4;
        self.icon_button(bx, ty, 26, 26, IC_PLUS, true, Act::SceneAdd);
        bx += 28;
        self.icon_button(
            bx,
            ty,
            26,
            26,
            IC_TRASH,
            scenes.len() > 1,
            Act::SceneRemove,
        );
    }

    fn draw_sources(&mut self, x: i32, y: i32, w: i32, h: i32) {
        self.dock(x, y, w, h, "Sources");
        let list_y = y + 29;
        let list_h = h - 29 - 30;
        let items = self.current_items();
        let count = items.len();
        let row_h = 26;
        let rows = (list_h - 4).max(0) / row_h;
        // Topmost item (highest index) is drawn first, like OBS.
        for pos in 0..rows as usize {
            if pos >= count {
                break;
            }
            let index = count - 1 - pos;
            let item = &items[index];
            let name = item.get_string("source").unwrap_or("").to_string();
            let visible = item.get_bool("visible").unwrap_or(true);
            let caps = item.get_object("caps").cloned().unwrap_or_default();
            let audio = caps.get_bool("audio").unwrap_or(false);
            let video = caps.get_bool("video").unwrap_or(false);
            let ry = list_y + 2 + pos as i32 * row_h;
            let selected = self.sel_item == Some(index);
            let hot = self.hover(x + 3, ry, w - 6, row_h - 1);
            if selected {
                self.round_box(x + 3, ry, w - 6, row_h - 1, 4, ROW_SEL, ROW_SEL_HI);
            } else if hot {
                self.fb.fill_round(x + 3, ry, w - 6, row_h - 1, 4, ROW_HI);
            }
            let tc = if visible { TEXT } else { MUTED };
            // Small type icon: monitor for video, speaker for audio-only.
            let itype = if video || !audio {
                IC_MONITOR
            } else {
                IC_SPEAKER
            };
            self.icon(x + 10, ry + 8, itype, if visible { MUTED } else { DISABLED });
            self.fb
                .text_clip(x + 26, ry + 4, &name, tc, 2, x + w - 56);
            // Visibility toggle (eye).
            let ex = x + w - 50;
            let ey = ry + 2;
            let ehot = self.hover(ex, ey, 22, 22);
            if ehot {
                let face = if selected { ROW_SEL_HI } else { BTN };
                self.fb.fill_round(ex, ey, 22, 22, 4, face);
            }
            if visible {
                self.icon_center(ex, ey, 22, 22, IC_EYE, TEXT);
            } else {
                let c = if selected { MUTED } else { DISABLED };
                self.icon_center(ex, ey, 22, 22, IC_EYE, c);
                for k in 0..11 {
                    self.fb.fill(ex + 5 + k, ey + 5 + k, 1, 1, c);
                }
            }
            self.push_hit(ex, ey, 22, 22, Act::ItemVisible(index));
            // Lock icon, like OBS (visual only).
            self.icon(x + w - 23, ry + 7, IC_LOCK, if selected { TEXT } else { MUTED });
            self.push_hit(x + 3, ry, w - 54, row_h - 1, Act::ItemSelect(index));
        }

        if count == 0 {
            // Empty-state hint like OBS.
            let cx = x + w / 2;
            let cy = list_y + (list_h / 2 - 44).max(4);
            self.round_box(cx - 16, cy, 32, 32, 6, PANEL_DEEP, LINE);
            self.fb
                .text_center(cx - 16, cy + 7, 32, "?", MUTED, 2);
            let l1 = "You don't have any sources.";
            self.fb
                .text_center(x + 4, cy + 42, w - 8, l1, MUTED, 1);
            let l2 = "Click + below to add one.";
            self.fb
                .text_center(x + 4, cy + 54, w - 8, l2, MUTED, 1);
        }

        // Bottom toolbar: add, remove, properties, filters, up, down.
        let ty = y + h - 28;
        let has_sel = self.sel_item.is_some();
        let can_up = self.sel_item.map(|i| i + 1 < count).unwrap_or(false);
        let can_down = self.sel_item.map(|i| i > 0).unwrap_or(false);
        let buttons: [(&[&str], Act, bool); 6] = [
            (IC_PLUS, Act::AddSource, true),
            (IC_TRASH, Act::ItemRemove, has_sel),
            (IC_GEAR, Act::ItemProps, has_sel),
            (IC_FILTER, Act::ItemFilters, has_sel),
            (IC_UP_SMALL, Act::ItemMove(1), has_sel && can_up),
            (IC_DOWN_SMALL, Act::ItemMove(-1), has_sel && can_down),
        ];
        let mut bx = x + 4;
        for (pat, act, enabled) in buttons {
            self.icon_button(bx, ty, 26, 26, pat, enabled, act);
            bx += 28;
        }
    }

    // -- preview area -------------------------------------------------------

    fn video_dims(&self) -> (i64, i64) {
        let video = self.state.get_object("video").cloned().unwrap_or_default();
        let vw = video.get_int("width").unwrap_or(1280).max(1) as i64;
        let vh = video.get_int("height").unwrap_or(720).max(1) as i64;
        (vw, vh)
    }

    fn draw_preview(&mut self, x: i32, y: i32, w: i32, h: i32) {
        if h < 50 || w < 50 {
            return;
        }
        self.fb.fill_round(x, y, w, h, 4, LETTERBOX);
        let (vw, vh) = self.video_dims();
        let area_x = x + 6;
        let area_y = y + 6;
        let area_w = (w - 12).max(1);
        let area_h = (h - 12).max(1);
        let (dw, _) = fit_video(area_w as i64, area_h as i64, vw, vh);
        let (pw, ph, rgba) = self.app.preview_rgba(dw as u32);
        let px = area_x + (area_w - pw as i32) / 2;
        let py = area_y + (area_h - ph as i32) / 2;
        self.fb.blit_rgba(px, py, pw, ph, &rgba);
    }

    fn draw_zoombar(&mut self, x: i32, y: i32, w: i32, h: i32, pct: i64) {
        self.fb.fill(x, y, w, h, PANEL);
        let ty = y + (h - 18) / 2;
        let text = format!("-   {}%   +   Scale to window", pct);
        self.fb.text_clip(x + 12, ty, &text, MUTED, 2, x + w - 30);
        let tx = x + 12 + Fb::text_w(&text, 2) + 8;
        self.icon(tx, y + (h - 7) / 2, IC_CHEV_DOWN, MUTED);
    }

    fn draw_context(&mut self, x: i32, y: i32, w: i32, h: i32) {
        self.round_box(x, y, w, h, 4, PANEL, LINE);
        let ty = y + (h - 18) / 2;
        let sel = self.selected_item();
        let label = match &sel {
            Some((_, name)) => name.as_str(),
            None => "No source selected",
        };
        let tc = if sel.is_some() { TEXT } else { MUTED };
        self.fb
            .text_clip(x + 12, ty, label, tc, 2, x + (w - 480).max(240));
        let mut bx = (x + 12 + Fb::text_w(label, 2) + 24).max(x + 260);
        let buttons: [(&[&str], &str, Act); 3] = [
            (IC_GEAR, "Properties", Act::ItemProps),
            (IC_FILTER, "Filters", Act::ItemFilters),
            (IC_TRANSFORM, "Transform", Act::ItemTransform),
        ];
        let has_sel = sel.is_some();
        let by = y + (h - 26) / 2;
        for (pat, text, act) in buttons {
            let bw = 10 + 13 + 6 + Fb::text_w(text, 2) + 10;
            if bx + bw > x + w - 8 {
                break;
            }
            self.icon_text_button(bx, by, bw, 26, pat, text, has_sel, act);
            bx += bw + 6;
        }
    }

    fn draw_message(&mut self, x: i32, y: i32, w: i32) {
        let Some((text, is_error)) = self.current_message() else {
            return;
        };
        let text = text.to_string();
        let tw = Fb::text_w(&text, 1);
        let bw = (tw + 16).min(w - 24).max(60);
        let bx = x + 12;
        self.fb.fill_round(bx, y, bw, 22, 4, PANEL);
        self.fb
            .frame(bx, y, bw, 22, if is_error { RED } else { GREEN });
        self.fb.text_clip(
            bx + 8,
            y + 8,
            &text,
            if is_error { ERROR } else { GREEN },
            1,
            bx + bw - 4,
        );
    }

    // -- bottom row ---------------------------------------------------------

    fn draw_bottom(&mut self, x: i32, y: i32, w: i32, h: i32) {
        let gap = 4;
        let usable = w - gap * 2;
        let mixer_w = usable * 49 / 100;
        let trans_w = usable * 24 / 100;
        let controls_w = usable - mixer_w - trans_w;
        self.draw_mixer(x, y, mixer_w, h);
        self.draw_transitions(x + mixer_w + gap, y, trans_w, h);
        self.draw_controls(x + mixer_w + gap + trans_w + gap, y, controls_w, h);
    }

    fn draw_mixer(&mut self, x: i32, y: i32, w: i32, h: i32) {
        self.dock(x, y, w, h, "Audio Mixer");
        let scene = self.current_scene();
        let items = self.current_items();
        let audio_items: Vec<(usize, String, f32, bool)> = items
            .iter()
            .enumerate()
            .filter(|(_, item)| {
                item.get_object("caps")
                    .and_then(|c| c.get_bool("audio"))
                    .unwrap_or(false)
            })
            .map(|(index, item)| {
                let name = item.get_string("source").unwrap_or("").to_string();
                let a = item.get_object("audio").cloned().unwrap_or_default();
                let volume = a.get_float("volume").unwrap_or(1.0) as f32;
                let muted = a.get_bool("muted").unwrap_or(false);
                (index, name, volume, muted)
            })
            .collect();

        if audio_items.is_empty() {
            self.fb.text_center(
                x + 8,
                y + 56,
                w - 16,
                "No audio sources in this scene",
                MUTED,
                1,
            );
            return;
        }

        let top = y + 30;
        let strip_w = 120;
        let body_h = h - 30 - 4;
        let fy = top + 46;
        let fh = (h - 46 - 30 - 36).max(40);
        for (slot, (index, name, volume, muted)) in audio_items.iter().enumerate() {
            let sx = x + 2 + slot as i32 * strip_w;
            if sx + 60 > x + w - 2 {
                break;
            }
            self.fb.fill(sx + strip_w - 1, top, 1, body_h, LINE);

            // Name, dropdown chevron and dB read-out.
            let tc = if *muted { MUTED } else { TEXT };
            self.fb
                .text_clip(sx + 12, top + 4, name, tc, 2, sx + strip_w - 24);
            self.icon(sx + strip_w - 22, top + 10, IC_CHEV_DOWN, MUTED);
            let db_text = if *muted || *volume <= 0.0 {
                "-inf dB".to_string()
            } else {
                let db = 20.0 * volume.log10();
                format!("{db:+.1} dB")
            };
            self.fb.text(sx + 12, top + 24, &db_text, MUTED, 2);

            // Fader: thin groove, blue fill above the handle, white handle.
            let fx = sx + 14;
            self.fader_rects
                .insert((scene.clone(), *index), (fx, fy, 26, fh));
            self.push_hit(fx, fy, 26, fh, Act::Fader(scene.clone(), *index));
            let gx = fx + 6;
            self.fb.fill(gx, fy, 4, fh, PANEL_DEEP);
            let db = if *volume > 0.0 {
                20.0 * volume.log10()
            } else {
                -60.0
            };
            let rel = ((6.0 - db) / 66.0).clamp(0.0, 1.0);
            let knob_top = (fy + (rel * fh as f32) as i32 - 11).clamp(fy, fy + fh - 22);
            if knob_top > fy {
                self.fb.fill(gx, fy, 4, knob_top - fy, ACCENT);
            }
            let dragging = self
                .drag
                .as_ref()
                .map(|(s, i)| s == &scene && i == index)
                .unwrap_or(false);
            let kcolor = if dragging || self.hover(fx, fy, 26, fh) {
                0xb4b4b4
            } else {
                TEXT
            };
            self.fb.fill_round(fx + 2, knob_top, 12, 22, 3, kcolor);

            // Level meter with dim segments and bright foreground.
            let mx = fx + 28;
            let mw = 12;
            let level = if *muted {
                0.0
            } else {
                self.levels
                    .get(&(scene.clone(), *index))
                    .copied()
                    .unwrap_or(0.0)
            };
            let level_db = if level > 0.0 {
                20.0 * level.log10()
            } else {
                -60.0
            };
            let frac = ((level_db + 60.0) / 60.0).clamp(0.0, 1.0);
            let mut filled = (frac * fh as f32) as i32;
            let green_h = (fh as f32 * 40.0 / 60.0) as i32;
            let yellow_h = (fh as f32 * 14.0 / 60.0) as i32;
            let red_h = fh - green_h - yellow_h;
            let mut bottom = fy + fh;
            for (seg_h, bright, dim) in [
                (green_h, GREEN, GREEN_DIM),
                (yellow_h, YELLOW, YELLOW_DIM),
                (red_h, RED, RED_DIM),
            ] {
                bottom -= seg_h;
                self.fb.fill(mx, bottom, mw, seg_h, dim);
                let take = filled.min(seg_h);
                if take > 0 {
                    self.fb.fill(mx, bottom + seg_h - take, mw, take, bright);
                    filled -= take;
                }
            }
            // dB scale marks and labels (0 .. -60 dB).
            for db_mark in [0, -6, -12, -18, -24, -30, -36, -42, -48, -54, -60] {
                let t = (-db_mark as f32 / 60.0).clamp(0.0, 1.0);
                let ty = fy + (t * (fh - 1) as f32) as i32;
                let major = db_mark % 12 == 0;
                let tc = if major { MUTED } else { DISABLED };
                self.fb
                    .fill(mx + mw + 2, ty, if major { 5 } else { 3 }, 1, tc);
                if major {
                    let label = db_mark.to_string();
                    self.fb.text(mx + mw + 9, (ty - 3).max(fy), &label, MUTED, 1);
                }
            }

            // Mute button (speaker icon, red when muted).
            let my = fy + fh + 6;
            let mhot = self.hover(sx + 10, my, 26, 24);
            if mhot {
                self.fb.fill_round(sx + 10, my, 26, 24, 4, BTN);
            }
            if *muted {
                self.icon_center(sx + 10, my, 26, 24, IC_SPEAKER_MUTED, RED);
            } else {
                self.icon_center(sx + 10, my, 26, 24, IC_SPEAKER, TEXT);
            }
            self.push_hit(sx + 10, my, 26, 24, Act::Mute(scene.clone(), *index));
        }
    }

    fn draw_transitions(&mut self, x: i32, y: i32, w: i32, h: i32) {
        self.dock(x, y, w, h, "Scene Transitions");
        let inner_x = x + 10;
        let inner_w = w - 20;
        if inner_w < 80 {
            return;
        }
        let (id, ms) = self.transition_info();

        // Transition combo box; a click cycles to the next transition.
        let cy = y + 38;
        let ch = 28;
        let hot = self.hover(inner_x, cy, inner_w, ch);
        self.round_box(
            inner_x,
            cy,
            inner_w,
            ch,
            4,
            if hot { INPUT_FOCUS } else { INPUT },
            if hot { ACCENT } else { INPUT_BORDER },
        );
        self.fb
                            .text_clip(inner_x + 10, cy + 5, &id, TEXT, 2, inner_x + inner_w - 28);
        self.icon(inner_x + inner_w - 22, cy + 10, IC_CHEV_DOWN, TEXT);
        self.push_hit(inner_x, cy, inner_w, ch, Act::CycleTransition(1));

        // Duration label and spin box.
        let dy = cy + ch + 14;
        self.fb.text(inner_x, dy + 5, "Duration", TEXT, 2);
        let sp_w = 104;
        let sp_x = inner_x + inner_w - sp_w;
        let focused = self.focus == Focus::TransMs;
        let shown = if focused {
            self.trans_ms_text.clone()
        } else {
            ms.to_string()
        };
        let sp_hot = self.hover(sp_x, dy, sp_w - 22, 28);
        let face = if focused || sp_hot { INPUT_FOCUS } else { INPUT };
        let border = if focused { ACCENT } else { INPUT_BORDER };
        self.round_box(sp_x, dy, sp_w, 28, 4, face, border);
        self.fb
            .text_clip(sp_x + 10, dy + 5, &shown, TEXT, 2, sp_x + sp_w - 24);
        // Spin arrows on the right side of the box.
        self.fb.fill(sp_x + sp_w - 22, dy + 1, 1, 26, LINE);
        let ax = sp_x + sp_w - 21;
        if self.hover(ax, dy + 1, 20, 13) {
            self.fb.fill_round(ax, dy + 1, 20, 13, 3, BTN_HI);
        }
        if self.hover(ax, dy + 14, 20, 13) {
            self.fb.fill_round(ax, dy + 14, 20, 13, 3, BTN_HI);
        }
        self.icon_center(ax, dy + 1, 20, 13, IC_UP_SMALL, TEXT);
        self.icon_center(ax, dy + 14, 20, 13, IC_DOWN_SMALL, TEXT);
        self.push_hit(ax, dy + 1, 20, 13, Act::TransStep(100));
        self.push_hit(ax, dy + 14, 20, 13, Act::TransStep(-100));
        self.push_hit(sp_x, dy, sp_w - 22, 28, Act::TransFieldFocus);
        self.fb
            .text(inner_x, dy + 40, "Click the box to change", DISABLED, 1);
        let _ = h;
    }

    fn draw_controls(&mut self, x: i32, y: i32, w: i32, h: i32) {
        self.dock(x, y, w, h, "Controls");
        let stream = self.output("streaming").get_bool("active").unwrap_or(false);
        let record = self.output("recording").get_bool("active").unwrap_or(false);
        let replay = self.output("replay").get_bool("active").unwrap_or(false);

        let rows: [(&str, Act, bool, bool); 7] = [
            (
                if stream { "Stop Streaming" } else { "Start Streaming" },
                Act::ToggleStream,
                true,
                stream,
            ),
            (
                if record { "Stop Recording" } else { "Start Recording" },
                Act::ToggleRecord,
                true,
                record,
            ),
            (
                if replay {
                    "Stop Replay Buffer"
                } else {
                    "Start Replay Buffer"
                },
                Act::ToggleReplay,
                true,
                replay,
            ),
            ("Save Replay", Act::SaveReplay, replay, false),
            ("Start Virtual Camera", Act::None, false, false),
            ("Studio Mode", Act::None, false, false),
            ("Settings", Act::OpenSettings, true, false),
        ];
        let bx = x + 8;
        let bw = (w - 16).max(40);
        let top = y + 32;
        let avail = h - 32 - 8;
        let gap = 4;
        let n = rows.len() as i32;
        let bh = ((avail - gap * (n - 1)) / n).clamp(16, 30);
        for (i, (label, act, enabled, active)) in rows.into_iter().enumerate() {
            let by = top + i as i32 * (bh + gap);
            self.control_button(bx, by, bw, bh, label, enabled, active, act);
        }
    }

    fn draw_status(&mut self, x: i32, y: i32, w: i32, h: i32) {
        self.fb.fill(x, y, w, h, PANEL);
        self.fb.fill(x, y, w, 1, LINE);
        let stream = self.output("streaming");
        let record = self.output("recording");
        let stream_on = stream.get_bool("active").unwrap_or(false);
        let record_on = record.get_bool("active").unwrap_or(false);
        let stream_time = fmt_time(stream.get_int("elapsed_ms").unwrap_or(0));
        let rec_time = fmt_time(record.get_int("elapsed_ms").unwrap_or(0));
        let video = self.state.get_object("video").cloned().unwrap_or_default();
        let info = format!(
            "{}x{} @ {} fps",
            video.get_int("width").unwrap_or(1280),
            video.get_int("height").unwrap_or(720),
            video.get_int("fps").unwrap_or(30)
        );
        let ty = y + (h - 18) / 2;
        let mut rx = x + w - 12;
        // Output info on the far right.
        rx -= Fb::text_w(&info, 2);
        self.fb.text(rx, ty, &info, MUTED, 2);
        rx -= 18;
        // Recording timer with a dot.
        rx -= Fb::text_w(&rec_time, 2);
        self.fb
            .text(rx, ty, &rec_time, if record_on { TEXT } else { MUTED }, 2);
        rx -= 16;
        self.fb
            .dot(rx, ty + 3, 8, if record_on { RED } else { INPUT_BORDER });
        rx -= 20;
        // Streaming timer with a dot.
        rx -= Fb::text_w(&stream_time, 2);
        self.fb
            .text(rx, ty, &stream_time, if stream_on { TEXT } else { MUTED }, 2);
        rx -= 16;
        self.fb
            .dot(rx, ty + 3, 8, if stream_on { RED } else { INPUT_BORDER });
    }

    // -- dialogs ------------------------------------------------------------

    fn dialog_frame(&mut self, dx: i32, dy: i32, dw: i32, dh: i32, title: &str) {
        self.fb.blend(dx + 5, dy + 6, dw, dh, 0x000000, 120);
        self.fb.fill_round(dx, dy, dw, dh, 4, LINE);
        self.fb.fill_round(dx + 1, dy + 1, dw - 2, dh - 2, 3, DIALOG);
        self.fb.fill_round(dx + 1, dy + 1, dw - 2, 28, 3, DIALOG_TITLE);
        self.fb.fill(dx + 4, dy + 14, dw - 8, 15, DIALOG_TITLE);
                    self.fb.text_clip(dx + 12, dy + 5, title, TEXT, 2, dx + dw - 12);
    }

    fn dialog_buttons(&mut self, dx: i32, dy: i32, dw: i32, dh: i32) {
        let by = dy + dh - 14 - 26;
        self.button_lg(dx + dw - 14 - 88, by, 88, 26, "OK", true, Act::DialogOk);
        self.button_lg(
            dx + dw - 14 - 88 - 8 - 88,
            by,
            88,
            26,
            "Cancel",
            true,
            Act::DialogCancel,
        );
    }

    fn dialog_error_line(&mut self, dx: i32, dw: i32, y: i32) {
        if let Some((text, is_error)) = self.current_message() {
            if is_error {
                let text = text.to_string();
                self.fb
                    .text_clip(dx + 16, y, &text, ERROR, 1, dx + dw - 16);
            }
        }
    }

    fn draw_dialog(&mut self, w: i32, h: i32) {
        let dlg = self.dialog.clone();
        match &dlg {
            Dialog::None => {}
            Dialog::AddScene { name } => {
                let dw = 460;
                let dh = 176;
                let dx = (w - dw) / 2;
                let dy = (h - dh) / 2;
                self.dialog_frame(dx, dy, dw, dh, "Add Scene");
                self.fb.text(dx + 16, dy + 44, "Scene Name", TEXT, 2);
                let focused = self.focus == Focus::Row(0);
                self.field(dx + 16, dy + 64, dw - 32, 28, name, focused);
                self.push_hit(dx + 16, dy + 64, dw - 32, 28, Act::FieldFocus(0));
                self.dialog_error_line(dx, dw, dy + dh - 50);
                self.dialog_buttons(dx, dy, dw, dh);
            }
            Dialog::AddSource { types, sel, name } => {
                let dw = 580;
                let dh = 400.min(h - 60);
                let dx = (w - dw) / 2;
                let dy = (h - dh) / 2;
                self.dialog_frame(dx, dy, dw, dh, "Add Source");
                let list_x = dx + 16;
                let list_y = dy + 38;
                let list_w = dw / 2 - 24;
                let list_h = dh - 38 - 34 - 50;
                self.round_box(list_x, list_y, list_w, list_h, 4, PANEL_DEEP, LINE);
                let rows = (list_h - 4).max(0) / 28;
                for (i, t) in types.iter().enumerate() {
                    if i >= rows as usize {
                        break;
                    }
                    let ry = list_y + 2 + i as i32 * 28;
                    let selected = *sel == Some(i);
                    let hot = self.hover(list_x + 3, ry, list_w - 6, 27);
                    if selected {
                        self.round_box(list_x + 3, ry, list_w - 6, 27, 4, ROW_SEL, ROW_SEL_HI);
                    } else if hot {
                        self.fb.fill_round(list_x + 3, ry, list_w - 6, 27, 4, ROW_HI);
                    }
                    self.fb
                        .text_clip(list_x + 12, ry + 5, t, TEXT, 2, list_x + list_w - 8);
                    self.push_hit(list_x + 3, ry, list_w - 6, 27, Act::DialogSelectType(i));
                }
                if types.is_empty() {
                    self.fb
                        .text(list_x + 12, list_y + 12, "(no source types)", DISABLED, 1);
                }
                let rx = dx + dw / 2;
                self.fb.text(rx, dy + 44, "Name", TEXT, 2);
                let focused = self.focus == Focus::Row(0);
                let fw = dx + dw - 16 - rx;
                self.field(rx, dy + 64, fw, 28, name, focused);
                self.push_hit(rx, dy + 64, fw, 28, Act::FieldFocus(0));
                self.fb
                    .text(rx, dy + 104, "Pick a type, then OK.", DISABLED, 1);
                self.dialog_error_line(dx, dw, dy + dh - 50);
                self.dialog_buttons(dx, dy, dw, dh);
            }
            Dialog::Props(p) => self.draw_props(p, w, h),
            Dialog::Transform(t) => self.draw_transform(t, w, h),
            Dialog::Filters(f) => self.draw_filters(f, w, h),
            Dialog::Settings(s) => self.draw_settings(s, w, h),
        }
    }

    fn draw_props(&mut self, p: &PropsState, w: i32, h: i32) {
        let dw = (w - 80).clamp(440, 680);
        let row_h = 34;
        let n = p.rows.len().max(1) as i32;
        let max_content = h - 60 - 28 - 10 - 56;
        let max_rows = (max_content / row_h).max(1);
        let visible = n.min(max_rows);
        let dh = 28 + 10 + visible * row_h + 56;
        let dx = (w - dw) / 2;
        let dy = (h - dh) / 2;
        let title = p.title.clone();
        self.dialog_frame(dx, dy, dw, dh, &title);
        let field_x = dx + 230;
        let field_w = dw - 230 - 16;
        for (i, row) in p.rows.iter().enumerate() {
            if i as i32 >= visible {
                break;
            }
            let ry = dy + 38 + i as i32 * row_h;
            let label = if row.description.is_empty() {
                row.name.clone()
            } else {
                row.description.clone()
            };
            self.fb
                .text_clip(dx + 16, ry + 8, &label, TEXT, 2, field_x - 8);
            match row.kind.as_str() {
                "bool" => {
                    let on = matches!(row.value, Value::Bool(true));
                    let bx = field_x;
                    let by = ry + 5;
                    let hot = self.hover(bx, by, 24, 24);
                    let face = if hot { BTN_HI } else { BTN };
                    let border = if hot { INPUT_BORDER } else { BTN };
                    self.round_box(bx, by, 24, 24, 4, face, border);
                    if on {
                        self.fb.fill_round(bx + 6, by + 6, 12, 12, 2, ACCENT);
                    }
                    self.push_hit(bx, by, 24, 24, Act::DialogPropToggle(i));
                }
                "list" => {
                    let hot = self.hover(field_x, ry + 4, field_w, 26);
                    let face = if hot { INPUT_FOCUS } else { INPUT };
                    self.round_box(field_x, ry + 4, field_w, 26, 4, face, INPUT_BORDER);
                    let value = as_str(&row.value).to_string();
                    self.fb.text_clip(
                        field_x + 8,
                        ry + 8,
                        &value,
                        TEXT,
                        2,
                        field_x + field_w - 24,
                    );
                    self.icon(
                        field_x + field_w - 20,
                        ry + 13,
                        IC_CHEV_DOWN,
                        MUTED,
                    );
                    self.push_hit(field_x, ry + 4, field_w, 26, Act::DialogPropToggle(i));
                }
                _ => {
                    let focused = self.focus == Focus::Row(i);
                    self.field(field_x, ry + 4, field_w, 26, &row.text, focused);
                    self.push_hit(field_x, ry + 4, field_w, 26, Act::FieldFocus(i));
                }
            }
        }
        if n > visible {
            self.fb.text(
                dx + 16,
                dy + 38 + visible * row_h - 2,
                "(more properties not shown)",
                DISABLED,
                1,
            );
        }
        self.dialog_error_line(dx, dw, dy + dh - 50);
        self.dialog_buttons(dx, dy, dw, dh);
    }

    fn draw_transform(&mut self, t: &TransformState, w: i32, h: i32) {
        let dw = 560;
        let row_h = 32;
        let n = 9i32;
        let dh = 28 + 8 + n * row_h + 52;
        let dx = (w - dw) / 2;
        let dy = (h - dh) / 2;
        let title = format!("Transform: {}", t.source);
        self.dialog_frame(dx, dy, dw, dh, &title);
        let labels = [
            "X", "Y", "Scale X", "Scale Y", "Rotation", "Crop left", "Crop top", "Crop right",
            "Crop bottom",
        ];
        let field_x = dx + 190;
        let field_w = dw - 190 - 16;
        for (i, label) in labels.iter().enumerate() {
            let ry = dy + 36 + i as i32 * row_h;
            self.fb.text(dx + 16, ry + 7, label, TEXT, 2);
            let focused = self.focus == Focus::Row(i);
            self.field(field_x, ry + 3, field_w, 26, &t.fields[i], focused);
            self.push_hit(field_x, ry + 3, field_w, 26, Act::FieldFocus(i));
        }
        self.dialog_error_line(dx, dw, dy + dh - 50);
        self.dialog_buttons(dx, dy, dw, dh);
    }

    fn draw_filters(&mut self, f: &FiltersState, w: i32, h: i32) {
        let dw = 580;
        let dh = 400.min(h - 60);
        let dx = (w - dw) / 2;
        let dy = (h - dh) / 2;
        let title = format!("Filters: {}", f.source);
        self.dialog_frame(dx, dy, dw, dh, &title);
        let list_x = dx + 16;
        let list_y = dy + 38;
        let list_w = dw - 32;
        let list_h = dh - 168;
        self.round_box(list_x, list_y, list_w, list_h, 4, PANEL_DEEP, LINE);
        let rows = (list_h - 4).max(0) / 30;
        for (i, (id, _)) in f.filters.iter().enumerate() {
            if i >= rows as usize {
                break;
            }
            let ry = list_y + 2 + i as i32 * 30;
            let remove_x = list_x + list_w - 8 - 88;
            let edit_x = remove_x - 6 - 64;
            self.fb                .text_clip(list_x + 12, ry + 6,
                id,
                TEXT,
                2,
                edit_x - 8,
            );
            self.button_lg(
                remove_x,
                ry + 3,
                88,
                24,
                "Remove",
                true,
                Act::DialogFilterRemove(i),
            );
            self.button_lg(
                edit_x,
                ry + 3,
                64,
                24,
                "Edit",
                true,
                Act::DialogFilterEdit(i),
            );
        }
        if f.filters.is_empty() {
            self.fb
                .text(list_x + 12, list_y + 12, "(no filters on this source)", DISABLED, 1);
        }

        // Add a filter: type chooser and Add button.
        let ay = list_y + list_h + 12;
        self.fb.text(dx + 16, ay, "Add filter", MUTED, 2);
        let cy = ay + 20;
        let has_type = !f.types.is_empty();
        let type_name = f.types.get(f.type_index).cloned().unwrap_or_default();
        let btn_w = 28;
        let add_w = 64;
        let lx = dx + 16;
        self.icon_button(
            lx,
            cy,
            btn_w,
            28,
            IC_CHEV_LEFT,
            has_type,
            Act::DialogFilterCycleType(-1),
        );
        let fx = lx + btn_w + 4;
        let add_x = dx + dw - 16 - add_w;
        let rx = add_x - 8 - btn_w;
        let fw = rx - 6 - fx;
        self.round_box(fx, cy, fw, 28, 4, INPUT, INPUT_BORDER);
        self.fb.text_center(
            fx,
            cy + 7,
            fw,
            &type_name,
            if has_type { TEXT } else { DISABLED },
            2,
        );
        self.icon_button(rx, cy, btn_w, 28, IC_CHEV_RIGHT, has_type, Act::DialogFilterCycleType(1));
        self.button_lg(add_x, cy, add_w, 28, "Add", has_type, Act::DialogFilterAdd);
        self.dialog_error_line(dx, dw, dy + dh - 50);
        self.dialog_buttons(dx, dy, dw, dh);
    }

    fn draw_settings(&mut self, s: &SettingsState, w: i32, h: i32) {
        let dw = (w - 48).clamp(460, 920);
        let dh = (h - 50).min(500);
        let dx = (w - dw) / 2;
        let dy = (h - dh) / 2;
        self.dialog_frame(dx, dy, dw, dh, "Settings");

        // Tabs.
        let tab_n = SETTINGS_TABS.len() as i32;
        let tab_w = (dw - 16) / tab_n;
        let tab_y = dy + 34;
        let tab_h = 30;
        for (i, label) in SETTINGS_TABS.iter().enumerate() {
            let tx = dx + 8 + i as i32 * tab_w;
            let tw = tab_w - 2;
            let active = s.tab == i;
            let hot = self.hover(tx, tab_y, tw, tab_h);
            let face = if active {
                ROW_SEL
            } else if hot {
                BTN_HI
            } else {
                BTN_OFF
            };
            let border = if active {
                ROW_SEL_HI
            } else if hot {
                INPUT_BORDER
            } else {
                LINE
            };
            self.round_box(tx, tab_y, tw, tab_h, 4, face, border);
            let tc = if active { TEXT } else { MUTED };
            self.fb.text_center(tx, tab_y + 6, tw, label, tc, 2);
            self.push_hit(tx, tab_y, tw, tab_h, Act::DialogTab(i));
        }

        let content_y = tab_y + tab_h + 10;
        let content_h = dh - (content_y - dy) - 56;
        if s.tab == 6 {
            // Hotkeys: one label + binding field + Clear per registered hotkey.
            let row_h = 32;
            let rows = (content_h / row_h).max(0) as usize;
            let fx = dx + 280;
            let clear_x = dx + dw - 16 - 72;
            let fw = clear_x - 8 - fx;
            for (i, (_, label, binding)) in s.hotkeys.iter().enumerate() {
                if i >= rows {
                    break;
                }
                let ry = content_y + i as i32 * row_h;
                            self.fb.text_clip(dx + 16, ry + 7, label, TEXT, 2, fx - 8);
                let focused = self.focus == Focus::HotkeyField(i);
                self.field(fx, ry + 4, fw, 26, binding, focused);
                self.push_hit(fx, ry + 4, fw, 26, Act::FieldFocus(i));
                self.button_lg(
                    clear_x,
                    ry + 4,
                    72,
                    26,
                    "Clear",
                    true,
                    Act::DialogHotkeyClear(i),
                );
            }
            if s.hotkeys.is_empty() {
                self.fb
                    .text(dx + 16, content_y + 8, "(no hotkeys registered)", DISABLED, 1);
            }
            self.fb.text(
                dx + 16,
                content_y + content_h - 12,
                "Examples: F5, Ctrl+R, Ctrl+Shift+F9",
                DISABLED,
                1,
            );
        } else {
            let keys = tab_fields(s.tab);
            let row_h = 34;
            let fx = dx + 270;
            let fw = dx + dw - 16 - fx;
            for (i, key) in keys.iter().enumerate() {
                let ry = content_y + i as i32 * row_h;
                            self.fb.text_clip(dx + 16, ry + 8, field_label(key), TEXT, 2, fx - 8);
                let text = s.fields.get(*key).cloned().unwrap_or_default();
                let focused = self.focus == Focus::SettingsField(i);
                let shown = if *key == "stream.password" && !focused && !text.is_empty() {
                    "*".repeat(text.chars().count())
                } else {
                    text
                };
                self.field(fx, ry + 4, fw, 26, &shown, focused);
                self.push_hit(fx, ry + 4, fw, 26, Act::FieldFocus(i));
            }
            if s.tab == 5 {
                let by = content_y + keys.len() as i32 * row_h + 8;
                self.button_lg(dx + 16, by, 76, 28, "Load", true, Act::DialogCollectionLoad);
                self.button_lg(dx + 100, by, 76, 28, "Save", true, Act::DialogCollectionSave);
                self.fb.text(
                    dx + 190,
                    by + 11,
                    "Load reads the collection file; Save writes it.",
                    DISABLED,
                    1,
                );
            }
        }
        self.dialog_error_line(dx, dw, dy + dh - 50);
        self.dialog_buttons(dx, dy, dw, dh);
    }
}

/// Format milliseconds as `HH:MM:SS`.
pub fn fmt_time(ms: i64) -> String {
    let secs = (ms.max(0) / 1000) as i64;
    format!("{:02}:{:02}:{:02}", secs / 3600, (secs / 60) % 60, secs % 60)
}
