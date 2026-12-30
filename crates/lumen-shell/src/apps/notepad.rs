//! Блокнот: многострочный редактор с переносом слов, курсором, диалогами
//! «Открыть» и «Сохранить как». Ctrl+S / Ctrl+O / Ctrl+N.

use std::fs;
use std::path::Path;

use lumen_ui::{Canvas, Font, Rect};

use crate::apps::files::is_text_file;
use crate::fonts::Fonts;
use crate::icons;
use crate::keys::*;
use crate::theme::*;
use crate::ui;

const TOOLBAR_H: i32 = 48;
const PAD_X: i32 = 22;
const PAD_TOP: i32 = 10;
const LINE_H: i32 = 23;

pub enum NoteDialog {
    Open,
    Save { input: String },
}

struct WLine {
    start: usize,
    end: usize,
}

pub struct NotepadApp {
    pub text: Vec<char>,
    pub cursor: usize,
    pub path: Option<String>,
    pub dirty: bool,
    pub scroll: usize,
    pub dialog: Option<NoteDialog>,
    pub picker: Vec<(String, String)>,
    pub picker_sel: usize,
    pub notice: String,
}

fn btn_new(area: Rect) -> Rect {
    Rect::new(area.x + 16, area.y + 9, 84, 30)
}
fn btn_open(area: Rect) -> Rect {
    Rect::new(area.x + 16 + 84 + 8, area.y + 9, 94, 30)
}
fn btn_save(area: Rect) -> Rect {
    Rect::new(area.x + 16 + 84 + 8 + 94 + 8, area.y + 9, 104, 30)
}
fn text_rect(area: Rect) -> Rect {
    Rect::new(
        area.x + PAD_X,
        area.y + TOOLBAR_H + PAD_TOP,
        area.w - 2 * PAD_X,
        area.h - TOOLBAR_H - PAD_TOP - 8,
    )
}
fn save_panel(area: Rect) -> Rect {
    Rect::new(area.center().0 - 250, area.center().1 - 105, 500, 210)
}
fn save_input(panel: Rect) -> Rect {
    Rect::new(panel.x + 24, panel.y + 58, panel.w - 48, 40)
}
fn save_confirm(panel: Rect) -> Rect {
    Rect::new(panel.right() - 24 - 130, panel.bottom() - 24 - 36, 130, 36)
}
fn save_cancel(panel: Rect) -> Rect {
    let c = save_confirm(panel);
    Rect::new(c.x - 10 - 98, c.y, 98, 36)
}
fn open_panel(area: Rect) -> Rect {
    let w = 520;
    let h = (area.h - 40).clamp(240, 400);
    Rect::new(area.center().0 - w / 2, area.center().1 - h / 2, w, h)
}
fn open_cancel(panel: Rect) -> Rect {
    Rect::new(panel.right() - 24 - 96, panel.bottom() - 24 - 36, 96, 36)
}
fn open_row(panel: Rect, i: usize) -> Rect {
    Rect::new(panel.x + 16, panel.y + 78 + i as i32 * 34, panel.w - 32, 30)
}
fn open_visible(panel: Rect) -> usize {
    ((panel.h - 78 - 56) / 34).max(1) as usize
}

fn wrap(text: &[char], max_w: i32, f: &Font) -> Vec<WLine> {
    let n = text.len();
    let mut lines: Vec<WLine> = Vec::new();
    let mut i = 0usize;
    let max_w = max_w.max(20);
    loop {
        let start = i;
        let mut j = i;
        let mut w = 0i32;
        let mut last_space: Option<usize> = None;
        while j < n && text[j] != '\n' {
            let cw = f.char_advance(text[j]);
            if w + cw > max_w && j > start {
                break;
            }
            if text[j] == ' ' {
                last_space = Some(j);
            }
            w += cw;
            j += 1;
        }
        let mut end = j;
        if j < n && text[j] != '\n' && j > start {
            if let Some(sp) = last_space {
                if sp > start {
                    end = sp + 1;
                }
            }
        }
        lines.push(WLine { start, end });
        if j >= n {
            break;
        }
        if text[j] == '\n' {
            i = j + 1;
        } else {
            i = end;
            if i <= start {
                i = start + 1;
            }
        }
        if i > n {
            break;
        }
    }
    if lines.is_empty() {
        lines.push(WLine { start: 0, end: 0 });
    }
    lines
}

fn cursor_line(lines: &[WLine], cursor: usize) -> usize {
    for (i, l) in lines.iter().enumerate() {
        if cursor <= l.end {
            return i;
        }
    }
    lines.len().saturating_sub(1)
}

fn prefix_width(text: &[char], line: &WLine, cursor: usize, f: &Font) -> i32 {
    let end = cursor.min(line.end).max(line.start);
    let mut w = 0;
    for i in line.start..end {
        w += f.char_advance(text[i]);
    }
    w
}

fn index_at_x(text: &[char], line: &WLine, tx: i32, f: &Font) -> usize {
    let mut w = 0;
    let mut best = line.start;
    let mut best_d = (0 - tx).abs();
    for p in line.start..line.end {
        w += f.char_advance(text[p]);
        let d = (w - tx).abs();
        if d < best_d {
            best_d = d;
            best = p + 1;
        }
    }
    best
}

impl NotepadApp {
    pub fn new() -> NotepadApp {
        let mut app = NotepadApp {
            text: Vec::new(),
            cursor: 0,
            path: None,
            dirty: false,
            scroll: 0,
            dialog: None,
            picker: Vec::new(),
            picker_sel: 0,
            notice: String::new(),
        };
        let welcome = "/home/user/Documents/welcome.txt";
        if Path::new(welcome).exists() {
            app.open_path(welcome);
        }
        app
    }

    pub fn title(&self) -> String {
        match &self.path {
            Some(p) => Path::new(p)
                .file_name()
                .map(|s| s.to_string_lossy().to_string())
                .unwrap_or_else(|| "Блокнот".to_string()),
            None => "Блокнот".to_string(),
        }
    }

    pub fn has_dialog(&self) -> bool {
        self.dialog.is_some()
    }

    pub fn open_path(&mut self, p: &str) -> bool {
        match fs::read_to_string(p) {
            Ok(s) => {
                self.text = s.chars().collect();
                self.cursor = 0;
                self.path = Some(p.to_string());
                self.dirty = false;
                self.scroll = 0;
                self.dialog = None;
                self.notice.clear();
                true
            }
            Err(_) => {
                self.notice = format!("Не удалось открыть {}", p);
                false
            }
        }
    }

    fn new_doc(&mut self) {
        self.text.clear();
        self.cursor = 0;
        self.path = None;
        self.dirty = false;
        self.scroll = 0;
        self.notice.clear();
    }

    fn save(&mut self) {
        match self.path.clone() {
            Some(p) => {
                self.save_to(&p);
            }
            None => {
                self.dialog = Some(NoteDialog::Save {
                    input: "Заметка.txt".to_string(),
                });
            }
        }
    }

    fn save_to(&mut self, path: &str) -> bool {
        let content: String = self.text.iter().collect();
        match fs::write(path, content) {
            Ok(_) => {
                self.path = Some(path.to_string());
                self.dirty = false;
                self.notice = format!("Сохранено: {}", path);
                true
            }
            Err(e) => {
                self.notice = format!("Ошибка сохранения: {}", e);
                false
            }
        }
    }

    fn confirm_save(&mut self) {
        let raw = match &self.dialog {
            Some(NoteDialog::Save { input }) => input.trim().to_string(),
            _ => return,
        };
        self.dialog = None;
        if raw.is_empty() {
            self.notice = "Пустое имя файла".to_string();
            return;
        }
        let full = if raw.starts_with('/') {
            raw
        } else {
            format!("/home/user/{}", raw)
        };
        self.save_to(&full);
    }

    fn open_dialog(&mut self) {
        self.picker.clear();
        let mut dirs = vec![
            "/home/user/Documents".to_string(),
            "/home/user".to_string(),
        ];
        if Path::new("/mnt/data").is_dir() {
            dirs.push("/mnt/data".to_string());
        }
        if Path::new("/mnt/hgfs").is_dir() {
            if let Ok(rd) = fs::read_dir("/mnt/hgfs") {
                let mut shares: Vec<String> = rd
                    .flatten()
                    .map(|e| e.path())
                    .filter(|p| p.is_dir())
                    .map(|p| p.to_string_lossy().to_string())
                    .collect();
                shares.sort();
                dirs.extend(shares);
            }
        }
        for d in dirs {
            if let Ok(rd) = fs::read_dir(&d) {
                let mut items: Vec<(String, String)> = rd
                    .flatten()
                    .filter_map(|e| {
                        let p = e.path();
                        if p.is_file() && is_text_file(&p) {
                            Some((
                                e.file_name().to_string_lossy().to_string(),
                                p.to_string_lossy().to_string(),
                            ))
                        } else {
                            None
                        }
                    })
                    .collect();
                items.sort_by(|a, b| a.0.to_lowercase().cmp(&b.0.to_lowercase()));
                self.picker.extend(items);
            }
        }
        self.picker_sel = 0;
        self.dialog = Some(NoteDialog::Open);
    }

    fn insert_char(&mut self, ch: char) {
        let pos = self.cursor.min(self.text.len());
        self.text.insert(pos, ch);
        self.cursor = pos + 1;
        self.dirty = true;
    }

    fn scroll_to_cursor(&mut self, fonts: &Fonts, area: Rect) {
        let tr = text_rect(area);
        let lines = wrap(&self.text, tr.w, &fonts.f15);
        let ci = cursor_line(&lines, self.cursor);
        let visible = (tr.h / LINE_H).max(1) as usize;
        if ci < self.scroll {
            self.scroll = ci;
        }
        if ci >= self.scroll + visible {
            self.scroll = ci + 1 - visible;
        }
        let max_scroll = lines.len().saturating_sub(visible);
        if self.scroll > max_scroll {
            self.scroll = max_scroll;
        }
    }

    fn move_vertical(&mut self, lines: &[WLine], delta: i32, f: &Font) {
        if lines.is_empty() {
            return;
        }
        let ci = cursor_line(lines, self.cursor);
        let ni = ci as i32 + delta;
        if ni < 0 || ni as usize >= lines.len() {
            return;
        }
        let target = &lines[ni as usize];
        let tx = prefix_width(&self.text, &lines[ci], self.cursor, f);
        self.cursor = index_at_x(&self.text, target, tx, f);
    }

    pub fn draw(
        &mut self,
        c: &mut Canvas,
        fonts: &Fonts,
        area: Rect,
        mouse: Option<(i32, i32)>,
        blink: bool,
    ) {
        if area.w < 240 || area.h < 120 {
            return;
        }
        // --- панель инструментов ---
        let bn = btn_new(area);
        let bo = btn_open(area);
        let bs = btn_save(area);
        let hov = |r: Rect| matches!(mouse, Some((mx, my)) if r.contains(mx, my));
        ui::button(c, &fonts.f13b, bn, "Новый", ui::Btn::Ghost, hov(bn), true);
        ui::button(c, &fonts.f13b, bo, "Открыть", ui::Btn::Ghost, hov(bo), true);
        ui::button(c, &fonts.f13b, bs, "Сохранить", ui::Btn::Ghost, hov(bs), true);
        // имя файла справа
        let name = self.title();
        let label = if self.dirty {
            format!("{} •", name)
        } else {
            name
        };
        let clip_top = Rect::new(area.x + 340, area.y, area.w - 356, TOOLBAR_H);
        let shown = ui::fit_text(&fonts.f13, &label, clip_top.w);
        fonts.f13.draw_right(
            c,
            area.right() - 18,
            area.y + (TOOLBAR_H - fonts.f13.line_height) / 2,
            &shown,
            if self.dirty { ACCENT } else { TEXT_MUTE },
            clip_top,
        );
        c.fill_rect(area.x + 1, area.y + TOOLBAR_H - 1, area.w - 2, 1, BORDER_SOFT);

        // --- текст ---
        let tr = text_rect(area);
        let lines = wrap(&self.text, tr.w, &fonts.f15);
        let visible = (tr.h / LINE_H).max(1) as usize;
        let ci = cursor_line(&lines, self.cursor);
        if ci < self.scroll {
            self.scroll = ci;
        }
        if ci >= self.scroll + visible {
            self.scroll = ci + 1 - visible;
        }
        let max_scroll = lines.len().saturating_sub(visible);
        if self.scroll > max_scroll {
            self.scroll = max_scroll;
        }
        for vi in 0..visible {
            let li = self.scroll + vi;
            if li >= lines.len() {
                break;
            }
            let l = &lines[li];
            let s: String = self.text[l.start..l.end].iter().collect();
            let y = tr.y + vi as i32 * LINE_H;
            fonts
                .f15
                .draw_clip(c, tr.x, y + 2, &s, TEXT, Some(tr));
        }
        // курсор
        let dialog_open = self.dialog.is_some();
        if !dialog_open && blink {
            let l = &lines[ci];
            let cx = tr.x + prefix_width(&self.text, l, self.cursor, &fonts.f15);
            let cy = tr.y + (ci - self.scroll) as i32 * LINE_H + 3;
            if cy >= tr.y && cy + LINE_H - 4 <= tr.bottom() {
                c.fill_rect(cx, cy, 2, LINE_H - 4, ACCENT);
            }
        }
        // полоса прокрутки
        if lines.len() > visible {
            let track_x = area.right() - 8;
            let track_y = tr.y;
            let track_h = tr.h - 4;
            c.round_rect(Rect::new(track_x, track_y, 4, track_h), 2.0, BORDER_SOFT);
            let thumb_h = ((track_h as f32) * visible as f32 / lines.len() as f32).max(22.0) as i32;
            let max_s = (lines.len() - visible).max(1);
            let thumb_y = track_y
                + ((track_h - thumb_h) as f32 * self.scroll as f32 / max_s as f32) as i32;
            c.round_rect(Rect::new(track_x, thumb_y, 4, thumb_h), 2.0, ACCENT_DIM);
        }

        // уведомление
        if !self.notice.is_empty() && !dialog_open {
            let n = ui::fit_text(&fonts.f13, &self.notice, area.w - 44);
            fonts.f13.draw_clip(
                c,
                area.x + 22,
                area.bottom() - 22,
                &n,
                MINT,
                Some(area),
            );
        }

        // --- диалоги ---
        if let Some(d) = &self.dialog {
            c.fill_rect_a(area.x, area.y, area.w, area.h, 0x04060B, 0.62);
            match d {
                NoteDialog::Save { input } => {
                    let panel = save_panel(area);
                    c.round_rect_a(
                        Rect::new(panel.x - 4, panel.y + 6, panel.w + 8, panel.h + 6),
                        20.0,
                        0x000000,
                        0.35,
                    );
                    c.round_rect(panel, 16.0, SURFACE_2);
                    c.round_rect_stroke(panel, 16.0, BORDER, 1.0);
                    fonts.f17b.draw(c, panel.x + 24, panel.y + 20, "Сохранить файл", TEXT);
                    let inp = save_input(panel);
                    ui::input_field(c, fonts, inp, input, true, blink, "Например: Заметка.txt");
                    fonts.f13.draw_clip(
                        c,
                        panel.x + 24,
                        panel.y + 108,
                        "Относительный путь сохраняется в /home/user",
                        TEXT_MUTE,
                        Some(Rect::new(panel.x + 24, panel.y + 106, panel.w - 48, 22)),
                    );
                    fonts.f13.draw_clip(
                        c,
                        panel.x + 24,
                        panel.y + 126,
                        "Enter — сохранить, Esc — отмена",
                        TEXT_MUTE,
                        Some(Rect::new(panel.x + 24, panel.y + 124, panel.w - 48, 22)),
                    );
                    let b_ok = save_confirm(panel);
                    let b_cancel = save_cancel(panel);
                    ui::button(
                        c,
                        &fonts.f13b,
                        b_cancel,
                        "Отмена",
                        ui::Btn::Ghost,
                        hov(b_cancel),
                        true,
                    );
                    ui::button(
                        c,
                        &fonts.f13b,
                        b_ok,
                        "Сохранить",
                        ui::Btn::Primary,
                        hov(b_ok),
                        true,
                    );
                }
                NoteDialog::Open => {
                    let panel = open_panel(area);
                    c.round_rect_a(
                        Rect::new(panel.x - 4, panel.y + 6, panel.w + 8, panel.h + 6),
                        20.0,
                        0x000000,
                        0.35,
                    );
                    c.round_rect(panel, 16.0, SURFACE_2);
                    c.round_rect_stroke(panel, 16.0, BORDER, 1.0);
                    fonts.f17b.draw(c, panel.x + 24, panel.y + 18, "Открыть файл", TEXT);
                    fonts.f13.draw_clip(
                        c,
                        panel.x + 24,
                        panel.y + 50,
                        "Текстовые файлы из Документов и личной папки",
                        TEXT_MUTE,
                        Some(Rect::new(panel.x + 24, panel.y + 48, panel.w - 48, 22)),
                    );
                    let visible = open_visible(panel);
                    if self.picker.is_empty() {
                        fonts.f15.draw(
                            c,
                            panel.x + 24,
                            panel.y + 86,
                            "Текстовых файлов не найдено",
                            TEXT_MUTE,
                        );
                    }
                    let list_clip = Rect::new(
                        panel.x + 8,
                        panel.y + 74,
                        panel.w - 16,
                        (open_cancel(panel).y - 8) - (panel.y + 74),
                    );
                    for i in 0..visible.min(self.picker.len()) {
                        let r = open_row(panel, i);
                        if !list_clip.contains(r.x, r.y) {
                            break;
                        }
                        let sel = self.picker_sel == i;
                        let hovered =
                            matches!(mouse, Some((mx, my)) if r.contains(mx, my));
                        if sel || hovered {
                            c.round_rect_a_clip(
                                r,
                                8.0,
                                if sel { ACCENT_SOFT } else { SURFACE_3 },
                                1.0,
                                list_clip,
                            );
                        }
                        let cy = (r.y + r.h / 2) as f32;
                        icons::file_icon(c, (r.x + 18) as f32, cy, 14.0, TEXT_DIM);
                        let nm = ui::fit_text(&fonts.f15, &self.picker[i].0, r.w - 48);
                        fonts.f15.draw_clip(
                            c,
                            r.x + 36,
                            r.y + (r.h - fonts.f15.line_height) / 2,
                            &nm,
                            TEXT,
                            Some(list_clip),
                        );
                    }
                    let b_cancel = open_cancel(panel);
                    ui::button(
                        c,
                        &fonts.f13b,
                        b_cancel,
                        "Закрыть",
                        ui::Btn::Ghost,
                        hov(b_cancel),
                        true,
                    );
                }
            }
        }
    }

    pub fn on_click(
        &mut self,
        x: i32,
        y: i32,
        area: Rect,
        fonts: &Fonts,
    ) {
        // диалоги перехватывают клики
        if let Some(d) = &self.dialog {
            match d {
                NoteDialog::Save { .. } => {
                    let panel = save_panel(area);
                    if save_confirm(panel).contains(x, y) {
                        self.confirm_save();
                    } else if save_cancel(panel).contains(x, y) || !panel.contains(x, y) {
                        self.dialog = None;
                    }
                }
                NoteDialog::Open => {
                    let panel = open_panel(area);
                    if open_cancel(panel).contains(x, y) || !panel.contains(x, y) {
                        self.dialog = None;
                        return;
                    }
                    let visible = open_visible(panel);
                    for i in 0..visible.min(self.picker.len()) {
                        if open_row(panel, i).contains(x, y) {
                            self.picker_sel = i;
                            let p = self.picker[i].1.clone();
                            self.open_path(&p);
                            break;
                        }
                    }
                }
            }
            return;
        }
        if btn_new(area).contains(x, y) {
            self.new_doc();
            return;
        }
        if btn_open(area).contains(x, y) {
            self.open_dialog();
            return;
        }
        if btn_save(area).contains(x, y) {
            self.save();
            return;
        }
        let tr = text_rect(area);
        if tr.contains(x, y) {
            let lines = wrap(&self.text, tr.w, &fonts.f15);
            let li = self.scroll + ((y - tr.y) / LINE_H).max(0) as usize;
            if li < lines.len() {
                let target_x = x - tr.x;
                self.cursor = index_at_x(&self.text, &lines[li], target_x, &fonts.f15);
            }
        }
    }

    pub fn on_key(&mut self, ev: &KeyEvent, area: Rect, fonts: &Fonts) {
        // --- диалог открыт ---
        if self.dialog.is_some() {
            let mut close = false;
            match self.dialog.as_mut().unwrap() {
                NoteDialog::Save { input } => match ev.code {
                    KEY_ESC => close = true,
                    KEY_ENTER => {
                        self.confirm_save();
                        return;
                    }
                    KEY_BACKSPACE => {
                        input.pop();
                    }
                    _ => {
                        if !ev.ctrl && !ev.alt {
                            if let Some(ch) = ev.ch {
                                if !ch.is_control() {
                                    input.push(ch);
                                }
                            }
                        }
                    }
                },
                NoteDialog::Open => match ev.code {
                    KEY_ESC => close = true,
                    KEY_UP => {
                        self.picker_sel = self.picker_sel.saturating_sub(1);
                    }
                    KEY_DOWN => {
                        if self.picker_sel + 1 < self.picker.len() {
                            self.picker_sel += 1;
                        }
                    }
                    KEY_ENTER => {
                        if let Some((_, p)) = self.picker.get(self.picker_sel).cloned() {
                            self.open_path(&p);
                            return;
                        }
                    }
                    _ => {}
                },
            }
            if close {
                self.dialog = None;
            }
            return;
        }

        // --- горячие клавиши ---
        if ev.ctrl {
            match ev.code {
                KEY_S => {
                    self.save();
                }
                KEY_O => {
                    self.open_dialog();
                }
                KEY_N => {
                    self.new_doc();
                }
                _ => {}
            }
            return;
        }
        if ev.alt {
            return;
        }

        let tr = text_rect(area);
        let visible = (tr.h / LINE_H).max(1) as usize;
        let lines = wrap(&self.text, tr.w, &fonts.f15);
        let ci = cursor_line(&lines, self.cursor);
        match ev.code {
            KEY_ENTER => {
                self.insert_char('\n');
            }
            KEY_BACKSPACE => {
                if self.cursor > 0 {
                    let pos = self.cursor.min(self.text.len());
                    if pos > 0 {
                        self.text.remove(pos - 1);
                        self.cursor = pos - 1;
                        self.dirty = true;
                    }
                }
            }
            KEY_DELETE => {
                if self.cursor < self.text.len() {
                    self.text.remove(self.cursor);
                    self.dirty = true;
                }
            }
            KEY_LEFT => {
                self.cursor = self.cursor.saturating_sub(1);
            }
            KEY_RIGHT => {
                self.cursor = (self.cursor + 1).min(self.text.len());
            }
            KEY_UP => {
                self.move_vertical(&lines, -1, &fonts.f15);
            }
            KEY_DOWN => {
                self.move_vertical(&lines, 1, &fonts.f15);
            }
            KEY_HOME => {
                self.cursor = lines[ci].start;
            }
            KEY_END => {
                self.cursor = lines[ci].end;
            }
            KEY_PAGEUP => {
                let target = ci.saturating_sub(visible);
                self.cursor = lines[target].start;
            }
            KEY_PAGEDOWN => {
                let target = (ci + visible).min(lines.len() - 1);
                self.cursor = lines[target].start;
            }
            KEY_TAB => {
                for _ in 0..4 {
                    self.insert_char(' ');
                }
            }
            _ => {
                if let Some(ch) = ev.ch {
                    if !ch.is_control() {
                        self.insert_char(ch);
                    }
                }
            }
        }
        self.scroll_to_cursor(fonts, area);
    }

    pub fn on_wheel(&mut self, delta: i32, area: Rect, fonts: &Fonts) {
        let tr = text_rect(area);
        let lines = wrap(&self.text, tr.w, &fonts.f15);
        let visible = (tr.h / LINE_H).max(1) as usize;
        let max_scroll = lines.len().saturating_sub(visible);
        if delta > 0 {
            self.scroll = self.scroll.saturating_sub(3);
        } else if delta < 0 {
            self.scroll = (self.scroll + 3).min(max_scroll);
        }
    }
}
