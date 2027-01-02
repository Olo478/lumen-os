//! Файловый менеджер Lumen Files в стиле Проводника Windows: боковая панель
//! «Быстрый доступ» / «Этот компьютер», плитки дисков с занятостью, таблица
//! файлов (Имя / Дата изменения / Тип / Размер) и панель сведений внизу.

use std::ffi::CString;
use std::fs;
use std::path::{Path, PathBuf};
use std::time::Instant;

use lumen_ui::{Canvas, Rect};

use crate::clock;
use crate::fonts::Fonts;
use crate::icons;
use crate::keys::{KeyEvent, KEY_BACKSPACE, KEY_DOWN, KEY_ENTER, KEY_UP};
use crate::theme::*;
use crate::ui;

pub const ROW_H: i32 = 32;
pub const SIDEBAR_W: i32 = 212;
const TOOLBAR_H: i32 = 42;
const COLHDR_H: i32 = 28;
const DETAIL_H: i32 = 76;

pub enum FilesAction {
    None,
    OpenText(String),
    /// Открыть HTML в браузере (file://путь).
    OpenHtml(String),
    /// Установить .deb (центр совместимости).
    InstallDeb(String),
    /// Показать сведения о .exe (центр совместимости).
    InspectExe(String),
    /// Запустить .LOEF (Lumen OS Executable File).
    OpenLoef(String),
}

#[derive(Clone)]
pub struct Entry {
    pub name: String,
    pub path: PathBuf,
    pub is_dir: bool,
    pub size: String,
    pub size_bytes: u64,
    pub modified: String,
    pub kind: String,
}

#[derive(Clone)]
pub struct DriveInfo {
    pub name: String,
    pub mount: String,
    pub fs: String,
    pub total: u64,
    pub free: u64,
}

#[derive(Clone)]
enum SideAct {
    Quick(String),
    ThisPc,
    Drive(usize),
}

#[derive(Clone)]
struct SideItem {
    act: SideAct,
    label: String,
    icon: u8, // 0 папка, 1 компьютер, 2 диск
}

enum SideRow {
    Header(&'static str),
    Item(SideItem),
}

pub struct FilesApp {
    pub cwd: String,
    pub entries: Vec<Entry>,
    pub sel: Option<usize>,
    pub scroll: usize,
    /// Целевая строка прокрутки (колесо/стрелки меняют её, а `scroll_px` плавно догоняет).
    scroll_target: usize,
    scroll_px: f32,
    last_scroll_tick: Instant,
    pub notice: String,
    /// Показан ли экран «Этот компьютер» со списком дисков.
    is_this_pc: bool,
    drives: Vec<DriveInfo>,
    drive_sel: Option<usize>,
}

fn human_size(bytes: u64) -> String {
    let b = bytes as f64;
    if b < 1024.0 {
        format!("{} Б", bytes)
    } else if b < 1024.0 * 1024.0 {
        format!("{:.1} КБ", b / 1024.0)
    } else if b < 1024.0 * 1024.0 * 1024.0 {
        format!("{:.1} МБ", b / (1024.0 * 1024.0))
    } else {
        format!("{:.1} ГБ", b / (1024.0 * 1024.0 * 1024.0))
    }
}

fn space_of(path: &str) -> (u64, u64) {
    let c = match CString::new(path) {
        Ok(c) => c,
        Err(_) => return (0, 0),
    };
    unsafe {
        let mut st: libc::statvfs = std::mem::zeroed();
        if libc::statvfs(c.as_ptr(), &mut st) == 0 {
            let total = st.f_blocks as u64 * st.f_frsize as u64;
            let free = st.f_bavail as u64 * st.f_frsize as u64;
            (total, free)
        } else {
            (0, 0)
        }
    }
}

fn is_mounted(path: &str) -> bool {
    if let Ok(mounts) = fs::read_to_string("/proc/mounts") {
        for line in mounts.lines() {
            let mut it = line.split_whitespace();
            let _dev = it.next();
            if let Some(mp) = it.next() {
                if mp == path {
                    return true;
                }
            }
        }
    }
    false
}

fn kind_for(path: &Path, is_dir: bool) -> String {
    if is_dir {
        return "Папка".to_string();
    }
    let ext = path
        .extension()
        .and_then(|e| e.to_str())
        .map(|s| s.to_lowercase())
        .unwrap_or_default();
    match ext.as_str() {
        "txt" => "Текст".into(),
        "md" => "Markdown".into(),
        "html" | "htm" => "HTML".into(),
        "deb" => "Пакет .deb".into(),
        "exe" => "EXE".into(),
        "loef" => "Lumen OS Executable (.LOEF)".into(),
        "json" => "JSON".into(),
        "png" | "jpg" | "jpeg" | "gif" | "webp" | "bmp" => "Изображение".into(),
        "pdf" => "PDF".into(),
        "" => "Файл".into(),
        e => format!("Файл .{}", e),
    }
}

pub fn is_text_file(path: &Path) -> bool {
    match path.extension().and_then(|e| e.to_str()) {
        Some(ext) => matches!(
            ext.to_lowercase().as_str(),
            "txt"
                | "md"
                | "cfg"
                | "conf"
                | "json"
                | "log"
                | "ini"
                | "toml"
                | "rs"
                | "sh"
                | "csv"
                | "java"
                | "properties"
                | "yml"
                | "yaml"
                | "xml"
                | "html"
                | "css"
                | "js"
                | "py"
                | "c"
                | "h"
                | "lua"
                | "tsv"
                | "list"
                | "order"
        ),
        None => false,
    }
}

impl FilesApp {
    pub fn new() -> FilesApp {
        let mut app = FilesApp {
            cwd: "/home/user".to_string(),
            entries: Vec::new(),
            sel: None,
            scroll: 0,
            scroll_target: 0,
            scroll_px: 0.0,
            last_scroll_tick: Instant::now(),
            notice: String::new(),
            is_this_pc: true,
            drives: Vec::new(),
            drive_sel: None,
        };
        app.refresh_drives();
        app
    }

    fn refresh_drives(&mut self) {
        let mut v: Vec<DriveInfo> = Vec::new();
        if let Ok(mounts) = fs::read_to_string("/proc/mounts") {
            for line in mounts.lines() {
                let mut it = line.split_whitespace();
                let _dev = it.next();
                let mp = match it.next() {
                    Some(x) => x,
                    None => continue,
                };
                let fs = it.next().unwrap_or("").to_string();
                let (name, include) = if mp == "/" {
                    ("Локальный диск (/)".to_string(), true)
                } else if mp == "/mnt/data" {
                    ("Данные (/mnt/data)".to_string(), true)
                } else if mp == "/mnt/hgfs" {
                    ("Общие папки".to_string(), true)
                } else if let Some(rest) = mp.strip_prefix("/mnt/hgfs/") {
                    if !rest.is_empty() && !rest.contains('/') {
                        (format!("Общая папка ({})", rest), true)
                    } else {
                        (String::new(), false)
                    }
                } else {
                    (String::new(), false)
                };
                if !include {
                    continue;
                }
                if v.iter().any(|d| d.mount == mp) {
                    continue;
                }
                let (total, free) = space_of(mp);
                v.push(DriveInfo {
                    name,
                    mount: mp.to_string(),
                    fs,
                    total,
                    free,
                });
            }
        }
        self.drives = v;
    }

    pub fn refresh(&mut self) {
        self.entries.clear();
        self.sel = None;
        self.scroll = 0;
        self.scroll_target = 0;
        self.scroll_px = 0.0;
        match fs::read_dir(&self.cwd) {
            Ok(rd) => {
                for e in rd.flatten() {
                    let name = e.file_name().to_string_lossy().to_string();
                    if name.starts_with('.') && name != ".minecraft" {
                        continue;
                    }
                    let path = e.path();
                    let meta = match fs::metadata(&path) {
                        Ok(m) => m,
                        Err(_) => continue,
                    };
                    let is_dir = meta.is_dir();
                    let size_bytes = if is_dir { 0 } else { meta.len() };
                    let size = if is_dir {
                        String::new()
                    } else {
                        human_size(size_bytes)
                    };
                    let modified = meta
                        .modified()
                        .ok()
                        .and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok())
                        .map(|d| {
                            clock::fmt_datetime_short(d.as_secs() as i64 + clock::TZ_OFFSET)
                        })
                        .unwrap_or_default();
                    let kind = kind_for(&path, is_dir);
                    self.entries.push(Entry {
                        name,
                        path,
                        is_dir,
                        size,
                        size_bytes,
                        modified,
                        kind,
                    });
                }
            }
            Err(_) => {
                self.notice = format!("Не удалось открыть папку {}", self.cwd);
            }
        }
        self.entries.sort_by(|a, b| {
            b.is_dir
                .cmp(&a.is_dir)
                .then_with(|| a.name.to_lowercase().cmp(&b.name.to_lowercase()))
        });
    }

    pub fn navigate(&mut self, path: &str) {
        if Path::new(path).is_dir() {
            self.is_this_pc = false;
            self.cwd = path.to_string();
            self.notice.clear();
            self.refresh_drives();
            self.refresh();
        }
    }

    fn show_this_pc(&mut self) {
        self.is_this_pc = true;
        self.notice.clear();
        self.refresh_drives();
    }

    fn go_up(&mut self) {
        if self.is_this_pc {
            return;
        }
        if self.cwd != "/" {
            if let Some(parent) = Path::new(&self.cwd).parent() {
                let s = parent.to_string_lossy().to_string();
                let target = if s.is_empty() { "/".to_string() } else { s };
                self.navigate(&target);
            }
        }
    }

    fn side_entries(&self) -> Vec<(Option<&'static str>, SideItem)> {
        let mut v: Vec<(Option<&'static str>, SideItem)> = vec![
            (
                Some("БЫСТРЫЙ ДОСТУП"),
                SideItem {
                    act: SideAct::Quick("/home/user/Desktop".into()),
                    label: "Рабочий стол".into(),
                    icon: 0,
                },
            ),
            (
                None,
                SideItem {
                    act: SideAct::Quick("/home/user/Downloads".into()),
                    label: "Загрузки".into(),
                    icon: 0,
                },
            ),
            (
                None,
                SideItem {
                    act: SideAct::Quick("/home/user/Documents".into()),
                    label: "Документы".into(),
                    icon: 0,
                },
            ),
            (
                None,
                SideItem {
                    act: SideAct::Quick("/home/user/Pictures".into()),
                    label: "Изображения".into(),
                    icon: 0,
                },
            ),
            (
                None,
                SideItem {
                    act: SideAct::Quick("/home/user".into()),
                    label: "Главная".into(),
                    icon: 0,
                },
            ),
        ];
        if is_mounted("/mnt/hgfs") {
            v.push((
                None,
                SideItem {
                    act: SideAct::Quick("/mnt/hgfs".into()),
                    label: "Общие папки".into(),
                    icon: 0,
                },
            ));
        }
        if is_mounted("/mnt/data") {
            v.push((
                None,
                SideItem {
                    act: SideAct::Quick("/mnt/data".into()),
                    label: "Данные".into(),
                    icon: 0,
                },
            ));
        }
        v.push((
            Some("ЭТОТ КОМПЬЮТЕР"),
            SideItem {
                act: SideAct::ThisPc,
                label: "Этот компьютер".into(),
                icon: 1,
            },
        ));
        for (i, d) in self.drives.iter().enumerate() {
            v.push((
                None,
                SideItem {
                    act: SideAct::Drive(i),
                    label: d.name.clone(),
                    icon: 2,
                },
            ));
        }
        v
    }

    fn sidebar_layout(&self, area: Rect) -> Vec<(Rect, SideRow)> {
        let sb = Self::sidebar_rect(area);
        let mut out = Vec::new();
        let mut y = sb.y + 10;
        for (title, item) in self.side_entries() {
            if let Some(t) = title {
                out.push((Rect::new(sb.x + 16, y, sb.w - 24, 20), SideRow::Header(t)));
                y += 24;
            }
            out.push((
                Rect::new(sb.x + 8, y, sb.w - 16, 34),
                SideRow::Item(item),
            ));
            y += 36;
        }
        out
    }

    fn sidebar_rect(area: Rect) -> Rect {
        Rect::new(area.x, area.y, SIDEBAR_W, area.h)
    }
    fn pane_rect(area: Rect) -> Rect {
        Rect::new(area.x + SIDEBAR_W, area.y, area.w - SIDEBAR_W, area.h)
    }
    fn back_rect(pane: Rect) -> Rect {
        Rect::new(pane.x + 8, pane.y + 6, 30, 30)
    }
    fn btn_shortcut(pane: Rect) -> Rect {
        Rect::new(pane.right() - 150, pane.y + 6, 142, 30)
    }
    fn list_top(pane: Rect) -> i32 {
        pane.y + TOOLBAR_H + COLHDR_H
    }
    fn list_bottom(pane: Rect) -> i32 {
        pane.bottom() - DETAIL_H
    }
    fn visible_rows(pane: Rect) -> usize {
        ((Self::list_bottom(pane) - Self::list_top(pane)) / ROW_H).max(1) as usize
    }

    fn tile_rect(pane: Rect, i: usize) -> Rect {
        let cw = 300;
        let ch = 92;
        let gap = 14;
        let cols = ((pane.w - 36) / (cw + gap)).max(1);
        let x = pane.x + 18 + (i as i32 % cols) * (cw + gap);
        let y = pane.y + TOOLBAR_H + 42 + (i as i32 / cols) * (ch + gap);
        Rect::new(x, y, cw, ch)
    }

    fn row_index_at(&self, area: Rect, x: i32, y: i32) -> Option<usize> {
        if self.is_this_pc {
            return None;
        }
        let pane = Self::pane_rect(area);
        if !pane.contains(x, y) || y < Self::list_top(pane) || y >= Self::list_bottom(pane) {
            return None;
        }
        let rel = (y - Self::list_top(pane)) as f32 + self.scroll_px;
        if rel < 0.0 {
            return None;
        }
        let idx = (rel / ROW_H as f32).floor() as usize;
        if idx < self.entries.len() {
            Some(idx)
        } else {
            None
        }
    }

    /// Плавная прокрутка: экспоненциальное приближение пиксельного смещения.
    pub fn poll(&mut self) -> bool {
        let now = Instant::now();
        let dt = now
            .duration_since(self.last_scroll_tick)
            .as_secs_f32()
            .clamp(0.0, 0.05);
        self.last_scroll_tick = now;
        let target_px = self.scroll_target as f32 * ROW_H as f32;
        let diff = target_px - self.scroll_px;
        if diff.abs() < 0.5 {
            if self.scroll_px != target_px {
                self.scroll_px = target_px;
                self.scroll = self.scroll_target;
                return true;
            }
            return false;
        }
        let k = 1.0 - (-dt * 22.0).exp();
        let step = diff * k;
        let max_step = (dt * 1800.0).max(1.0);
        self.scroll_px += step.clamp(-max_step, max_step);
        self.scroll = ((self.scroll_px / ROW_H as f32).round() as i32).max(0) as usize;
        true
    }

    fn open_idx(&mut self, idx: usize) -> FilesAction {
        let e = match self.entries.get(idx) {
            Some(e) => e.clone(),
            None => return FilesAction::None,
        };
        let p = e.path.to_string_lossy().to_string();
        let ext = e
            .path
            .extension()
            .and_then(|x| x.to_str())
            .map(|x| x.to_lowercase())
            .unwrap_or_default();
        if e.is_dir {
            self.navigate(&p);
            FilesAction::None
        } else if ext == "deb" {
            self.notice = format!("Установка пакета «{}»…", e.name);
            FilesAction::InstallDeb(p)
        } else if ext == "exe" {
            self.notice = format!("Анализ «{}»…", e.name);
            FilesAction::InspectExe(p)
        } else if ext == "loef" {
            self.notice = format!("Запуск «{}»…", e.name);
            FilesAction::OpenLoef(p)
        } else if ext == "html" || ext == "htm" {
            self.notice.clear();
            FilesAction::OpenHtml(p)
        } else if is_text_file(&e.path) {
            self.notice.clear();
            FilesAction::OpenText(p)
        } else {
            self.notice = format!(
                "«{}» — не текстовый файл. Его можно открыть через Блокнот, указав путь.",
                e.name
            );
            FilesAction::None
        }
    }

    pub fn draw(&mut self, c: &mut Canvas, fonts: &Fonts, area: Rect, mouse: Option<(i32, i32)>) {
        if area.w < 320 || area.h < 160 {
            return;
        }
        if self.is_this_pc {
            self.refresh_drives();
        }
        let sidebar = Self::sidebar_rect(area);
        let pane = Self::pane_rect(area);

        // --- боковая панель ---
        c.fill_rect_clip(sidebar.x, sidebar.y, sidebar.w, sidebar.h, PANEL_DARK, area);
        c.fill_rect_clip(sidebar.right() - 1, sidebar.y, 1, sidebar.h, BORDER_SOFT, area);
        let layout = self.sidebar_layout(area);
        for (r, row) in &layout {
            match row {
                SideRow::Header(t) => {
                    fonts.f13b.draw_clip(c, r.x, r.y, t, TEXT_MUTE, Some(sidebar));
                }
                SideRow::Item(it) => {
                    let active = match &it.act {
                        SideAct::ThisPc => self.is_this_pc,
                        SideAct::Quick(p) => !self.is_this_pc && self.cwd == *p,
                        SideAct::Drive(i) => {
                            !self.is_this_pc
                                && self.drives.get(*i).map(|d| d.mount == self.cwd).unwrap_or(false)
                        }
                    };
                    let hov = matches!(mouse, Some((mx, my)) if r.contains(mx, my));
                    if active {
                        c.round_rect_a_clip(*r, 8.0, ACCENT_SOFT, 1.0, sidebar);
                    } else if hov {
                        c.round_rect_a_clip(*r, 8.0, SURFACE_2, 0.8, sidebar);
                    }
                    let cy = (r.y + r.h / 2) as f32;
                    match it.icon {
                        0 => icons::folder(c, (r.x + 18) as f32, cy, 15.0),
                        1 => icons::pc_icon(c, (r.x + 18) as f32, cy, 16.0),
                        _ => icons::drive_icon(c, (r.x + 18) as f32, cy, 16.0),
                    }
                    let ty = r.y + (r.h - fonts.f15.line_height) / 2;
                    fonts.f15.draw_clip(
                        c,
                        r.x + 34,
                        ty,
                        &it.label,
                        if active { TEXT } else { TEXT_DIM },
                        Some(*r),
                    );
                }
            }
        }

        // --- панель инструментов ---
        if !self.is_this_pc {
            let back = Self::back_rect(pane);
            let can_up = self.cwd != "/";
            let back_hover = can_up && matches!(mouse, Some((mx, my)) if back.contains(mx, my));
            if back_hover {
                c.round_rect(back, 9.0, SURFACE_2);
            }
            icons::back_arrow(
                c,
                (back.x + 15) as f32,
                (back.y + 15) as f32,
                14.0,
                if can_up {
                    if back_hover { TEXT } else { TEXT_DIM }
                } else {
                    TEXT_MUTE
                },
            );
            let shown_path = ui::fit_left(&fonts.f15b, &self.cwd, pane.w - 64 - 156);
            fonts.f15b.draw_clip(
                c,
                pane.x + 48,
                pane.y + (TOOLBAR_H - fonts.f15b.line_height) / 2,
                &shown_path,
                TEXT,
                Some(pane),
            );
            let sb = Self::btn_shortcut(pane);
            let sb_hov = matches!(mouse, Some((mx, my)) if sb.contains(mx, my));
            ui::button(c, &fonts.f13b, sb, "Создать ярлык", ui::Btn::Ghost, sb_hov, self.sel.is_some());
        } else {
            fonts.f15b.draw(
                c,
                pane.x + 18,
                pane.y + (TOOLBAR_H - fonts.f15b.line_height) / 2,
                "Этот компьютер",
                TEXT,
            );
        }
        c.fill_rect_clip(pane.x, pane.y + TOOLBAR_H - 1, pane.w, 1, BORDER_SOFT, area);

        if self.is_this_pc {
            self.draw_this_pc(c, fonts, pane, mouse);
        } else {
            self.draw_folder(c, fonts, pane, mouse, area);
        }

        // --- панель сведений внизу ---
        self.draw_details(c, fonts, pane, area);

        // --- уведомление ---
        if !self.notice.is_empty() {
            let n = ui::fit_text(&fonts.f13, &self.notice, pane.w - 28);
            fonts.f13.draw_clip(
                c,
                pane.x + 14,
                Self::list_bottom(pane) - 22,
                &n,
                AMBER,
                Some(pane),
            );
        }
    }

    fn draw_this_pc(&mut self, c: &mut Canvas, fonts: &Fonts, pane: Rect, mouse: Option<(i32, i32)>) {
        let title = format!("Устройства и диски ({})", self.drives.len());
        fonts
            .f15b
            .draw(c, pane.x + 18, pane.y + TOOLBAR_H + 12, &title, TEXT);
        if self.drives.is_empty() {
            fonts.f15.draw(
                c,
                pane.x + 18,
                pane.y + TOOLBAR_H + 50,
                "Устройства и диски не найдены",
                TEXT_MUTE,
            );
        }
        for (i, d) in self.drives.iter().enumerate() {
            let r = Self::tile_rect(pane, i);
            if r.bottom() > Self::list_bottom(pane) - 6 {
                break;
            }
            let selected = self.drive_sel == Some(i);
            let hov = matches!(mouse, Some((mx, my)) if r.contains(mx, my));
            if selected {
                c.round_rect(r, 12.0, ACCENT_SOFT);
                c.round_rect_stroke(r, 12.0, ACCENT, 1.5);
            } else if hov {
                c.round_rect(r, 12.0, SURFACE_2);
            } else {
                c.round_rect(r, 12.0, SURFACE);
            }
            icons::drive_card_icon(c, (r.x + 38) as f32, (r.y + r.h / 2) as f32, 42.0);
            let name = ui::fit_text(&fonts.f15b, &d.name, r.w - 78);
            fonts.f15b.draw_clip(c, r.x + 68, r.y + 12, &name, TEXT, Some(r));
            let free_txt = if d.total > 0 {
                format!("{} свободно из {}", human_size(d.free), human_size(d.total))
            } else {
                format!("{}", if d.fs.is_empty() { "—" } else { d.fs.as_str() })
            };
            fonts.f13.draw_clip(c, r.x + 68, r.y + 34, &free_txt, TEXT_DIM, Some(r));
            if d.total > 0 {
                let used = d.total.saturating_sub(d.free);
                let frac = (used as f32 / d.total as f32).clamp(0.0, 1.0);
                let bar = Rect::new(r.x + 68, r.y + 58, r.w - 86, 6);
                c.round_rect(bar, 3.0, SURFACE_3);
                let fw = ((bar.w as f32) * frac).max(4.0) as i32;
                let col = if frac > 0.9 { DANGER } else { ACCENT };
                c.round_rect(Rect::new(bar.x, bar.y, fw.min(bar.w), bar.h), 3.0, col);
            }
        }
    }

    fn draw_folder(
        &mut self,
        c: &mut Canvas,
        fonts: &Fonts,
        pane: Rect,
        mouse: Option<(i32, i32)>,
        area: Rect,
    ) {
        // заголовок колонок
        let hdr = Rect::new(pane.x, pane.y + TOOLBAR_H, pane.w, COLHDR_H);
        c.fill_rect_clip(hdr.x, hdr.y, hdr.w, hdr.h, SURFACE, area);
        c.fill_rect_clip(hdr.x, hdr.y + hdr.h - 1, hdr.w, 1, BORDER_SOFT, area);
        let x_date = pane.right() - 318;
        let x_type = pane.right() - 196;
        let ty = hdr.y + (hdr.h - fonts.f13.line_height) / 2;
        fonts.f13.draw_clip(c, pane.x + 44, ty, "Имя", TEXT_DIM, Some(hdr));
        fonts.f13.draw_clip(c, x_date, ty, "Дата изменения", TEXT_DIM, Some(hdr));
        fonts.f13.draw_clip(c, x_type, ty, "Тип", TEXT_DIM, Some(hdr));
        let sz = "Размер";
        let sw = fonts.f13.text_width(sz);
        fonts
            .f13
            .draw_clip(c, hdr.right() - 14 - sw, ty, sz, TEXT_DIM, Some(hdr));

        let top = Self::list_top(pane);
        let bottom = Self::list_bottom(pane);
        let clip = Rect::new(pane.x, top, pane.w, bottom - top);
        let visible = Self::visible_rows(pane);
        if self.entries.len() > visible {
            let max_scroll = self.entries.len() - visible;
            self.scroll = self.scroll.min(max_scroll);
            self.scroll_target = self.scroll_target.min(max_scroll);
        } else {
            self.scroll = 0;
            self.scroll_target = 0;
            self.scroll_px = 0.0;
        }
        if self.entries.is_empty() {
            let msg = "Папка пуста";
            let w = fonts.f15.text_width(msg);
            fonts.f15.draw(
                c,
                pane.x + pane.w / 2 - w / 2,
                top + (bottom - top) / 2 - 10,
                msg,
                TEXT_MUTE,
            );
        }
        let name_max = (x_date - pane.x - 48).max(60);
        let px_off = self.scroll_px.round() as i32;
        let first = (px_off.div_euclid(ROW_H)).max(0) as usize;
        let extra = if px_off % ROW_H != 0 { 1 } else { 0 };
        for vi in 0..(visible + extra + 1) {
            let idx = first + vi;
            if idx >= self.entries.len() {
                break;
            }
            let e = &self.entries[idx];
            let row_y = top + vi as i32 * ROW_H - (px_off % ROW_H);
            if row_y >= clip.bottom() || row_y + ROW_H <= top {
                continue;
            }
            let row = Rect::new(pane.x + 4, row_y, pane.w - 8, ROW_H);
            let hovered = matches!(mouse, Some((mx, my)) if row.contains(mx, my) && clip.contains(mx, my));
            let selected = self.sel == Some(idx);
            if selected {
                c.round_rect_a_clip(row, 6.0, ACCENT_SOFT, 1.0, clip);
            } else if hovered {
                c.round_rect_a_clip(row, 6.0, SURFACE_2, 0.7, clip);
            }
            let cy = (row.y + row.h / 2) as f32;
            if row.y + row.h - 1 >= top && row.y < bottom {
                if e.is_dir {
                    icons::folder(c, (row.x + 20) as f32, cy, 17.0);
                } else {
                    icons::file_icon(c, (row.x + 20) as f32, cy, 17.0, TEXT_DIM);
                }
                let name = ui::fit_text(&fonts.f15, &e.name, name_max);
                fonts.f15.draw_clip(
                    c,
                    row.x + 38,
                    row.y + (row.h - fonts.f15.line_height) / 2,
                    &name,
                    TEXT,
                    Some(clip),
                );
                fonts.f13.draw_clip(
                    c,
                    x_date,
                    row.y + (row.h - fonts.f13.line_height) / 2,
                    &e.modified,
                    TEXT_MUTE,
                    Some(clip),
                );
                let kind = ui::fit_text(&fonts.f13, &e.kind, x_type.max(0) + 0);
                let kx = x_type;
                let kw = (hdr.right() - 74 - kx).max(40);
                let kind = ui::fit_text(&fonts.f13, &kind, kw);
                fonts.f13.draw_clip(
                    c,
                    kx,
                    row.y + (row.h - fonts.f13.line_height) / 2,
                    &kind,
                    TEXT_DIM,
                    Some(clip),
                );
                fonts.f13.draw_right(
                    c,
                    row.right() - 12,
                    row.y + (row.h - fonts.f13.line_height) / 2,
                    &e.size,
                    TEXT_DIM,
                    clip,
                );
            }
        }

        // полоса прокрутки
        if self.entries.len() > visible {
            let track_x = pane.right() - 6;
            let track_y = top + 6;
            let track_h = (bottom - top) - 12;
            c.round_rect(Rect::new(track_x, track_y, 4, track_h), 2.0, BORDER_SOFT);
            let max_scroll = (self.entries.len() - visible).max(1);
            let thumb_h = ((track_h as f32) * visible as f32 / self.entries.len() as f32).max(24.0) as i32;
            let frac = (self.scroll_px / (max_scroll as f32 * ROW_H as f32)).clamp(0.0, 1.0);
            let thumb_y = track_y + ((track_h - thumb_h) as f32 * frac) as i32;
            c.round_rect(Rect::new(track_x, thumb_y, 4, thumb_h), 2.0, ACCENT_DIM);
        }
    }

    fn draw_details(&self, c: &mut Canvas, fonts: &Fonts, pane: Rect, area: Rect) {
        let d = Rect::new(pane.x, pane.bottom() - DETAIL_H, pane.w, DETAIL_H);
        c.fill_rect_clip(d.x, d.y, d.w, d.h, PANEL_DARK, area);
        c.fill_rect_clip(d.x, d.y, d.w, 1, BORDER_SOFT, area);
        let count_txt = format!(
            "Элементов: {}",
            if self.is_this_pc { self.drives.len() } else { self.entries.len() }
        );
        let ty0 = d.y + d.h - 22;
        fonts.f13.draw_clip(c, d.x + 16, ty0, &count_txt, TEXT_MUTE, Some(d));
        if self.is_this_pc {
            if let Some(i) = self.drive_sel {
                if let Some(dv) = self.drives.get(i) {
                    icons::drive_card_icon(c, (d.x + 38) as f32, (d.y + 36) as f32, 34.0);
                    fonts.f15b.draw_clip(c, d.x + 66, d.y + 8, &dv.name, TEXT, Some(d));
                    fonts.f13.draw_clip(
                        c,
                        d.x + 66,
                        d.y + 28,
                        &format!("Файловая система: {} · точка монтирования: {}", dv.fs, dv.mount),
                        TEXT_DIM,
                        Some(d),
                    );
                    if dv.total > 0 {
                        let used = dv.total.saturating_sub(dv.free);
                        fonts.f13.draw_clip(
                            c,
                            d.x + 66,
                            d.y + 46,
                            &format!(
                                "Занято: {} · Свободно: {} · Всего: {}",
                                human_size(used),
                                human_size(dv.free),
                                human_size(dv.total)
                            ),
                            TEXT_DIM,
                            Some(d),
                        );
                    }
                    return;
                }
            }
            fonts.f13.draw_clip(
                c,
                d.x + 120,
                ty0,
                "Выберите диск, чтобы увидеть сведения",
                TEXT_MUTE,
                Some(d),
            );
        } else if let Some(i) = self.sel {
            if let Some(e) = self.entries.get(i) {
                let cy = (d.y + 34) as f32;
                if e.is_dir {
                    icons::folder(c, (d.x + 36) as f32, cy, 28.0);
                } else {
                    icons::file_icon(c, (d.x + 36) as f32, cy, 28.0, TEXT_DIM);
                }
                fonts.f15b.draw_clip(c, d.x + 66, d.y + 8, &e.name, TEXT, Some(d));
                let meta = if e.is_dir {
                    format!("{} · изменён {}", e.kind, e.modified)
                } else {
                    format!("{} · {} · изменён {}", e.kind, e.size, e.modified)
                };
                fonts.f13.draw_clip(c, d.x + 66, d.y + 30, &meta, TEXT_DIM, Some(d));
            }
        }
    }

    pub fn on_click(&mut self, x: i32, y: i32, area: Rect, double: bool) -> FilesAction {
        // боковая панель
        for (r, row) in self.sidebar_layout(area) {
            if let SideRow::Item(it) = row {
                if r.contains(x, y) {
                    match it.act {
                        SideAct::ThisPc => self.show_this_pc(),
                        SideAct::Quick(p) => self.navigate(&p),
                        SideAct::Drive(i) => {
                            if let Some(d) = self.drives.get(i).cloned() {
                                self.navigate(&d.mount);
                            }
                        }
                    }
                    return FilesAction::None;
                }
            }
        }
        let pane = Self::pane_rect(area);
        if !pane.contains(x, y) {
            return FilesAction::None;
        }
        if self.is_this_pc {
            for i in 0..self.drives.len() {
                let r = Self::tile_rect(pane, i);
                if r.bottom() > Self::list_bottom(pane) - 6 {
                    break;
                }
                if r.contains(x, y) {
                    self.drive_sel = Some(i);
                    self.notice.clear();
                    if double {
                        if let Some(d) = self.drives.get(i).cloned() {
                            self.navigate(&d.mount);
                        }
                    }
                    return FilesAction::None;
                }
            }
            return FilesAction::None;
        }
        if Self::back_rect(pane).contains(x, y) {
            self.go_up();
            return FilesAction::None;
        }
        if Self::btn_shortcut(pane).contains(x, y) {
            if let Some(i) = self.sel {
                if let Some(e) = self.entries.get(i).cloned() {
                    let target = format!("file:{}", e.path.display());
                    match crate::desktop::create_shortcut_file(&e.name, &target) {
                        Ok(p) => {
                            let fname = p.rsplit('/').next().unwrap_or(&p).to_string();
                            self.notice = format!("Ярлык создан на рабочем столе: {}", fname);
                            crate::klog(&format!("files: ярлык {}", p));
                        }
                        Err(err) => self.notice = format!("Не удалось создать ярлык: {}", err),
                    }
                }
            } else {
                self.notice = "Выберите файл или папку для ярлыка".to_string();
            }
            return FilesAction::None;
        }
        if let Some(idx) = self.row_index_at(area, x, y) {
            self.sel = Some(idx);
            self.notice.clear();
            if double {
                return self.open_idx(idx);
            }
        }
        FilesAction::None
    }

    pub fn on_key(&mut self, ev: &KeyEvent, area: Rect) -> FilesAction {
        if self.is_this_pc {
            match ev.code {
                KEY_ENTER => {
                    if let Some(i) = self.drive_sel {
                        if let Some(d) = self.drives.get(i).cloned() {
                            self.navigate(&d.mount);
                        }
                    }
                }
                KEY_BACKSPACE => {}
                _ => {}
            }
            return FilesAction::None;
        }
        let pane = Self::pane_rect(area);
        let visible = Self::visible_rows(pane);
        match ev.code {
            KEY_DOWN => {
                if !self.entries.is_empty() {
                    let cur = self.sel.unwrap_or(0);
                    let next = if self.sel.is_none() {
                        0
                    } else {
                        (cur + 1).min(self.entries.len() - 1)
                    };
                    self.sel = Some(next);
                    if next >= self.scroll_target + visible {
                        self.scroll_target = next + 1 - visible;
                    }
                }
                FilesAction::None
            }
            KEY_UP => {
                if !self.entries.is_empty() {
                    let cur = self.sel.unwrap_or(0);
                    let next = cur.saturating_sub(1);
                    self.sel = Some(next);
                    if next < self.scroll_target {
                        self.scroll_target = next;
                    }
                }
                FilesAction::None
            }
            KEY_ENTER => {
                if let Some(idx) = self.sel {
                    return self.open_idx(idx);
                }
                FilesAction::None
            }
            KEY_BACKSPACE => {
                self.go_up();
                FilesAction::None
            }
            _ => FilesAction::None,
        }
    }

    pub fn on_wheel(&mut self, delta: i32, area: Rect) {
        if self.is_this_pc {
            return;
        }
        let pane = Self::pane_rect(area);
        let visible = Self::visible_rows(pane);
        if self.entries.len() <= visible {
            return;
        }
        let max_scroll = self.entries.len() - visible;
        if delta > 0 {
            self.scroll_target = self.scroll_target.saturating_sub(3);
        } else if delta < 0 {
            self.scroll_target = (self.scroll_target + 3).min(max_scroll);
        }
    }
}
