//! «Steam» — игровой лаунчер Lumen OS в оформлении Steam: библиотека .exe,
//! добавление по пути и сканированием папок, запуск через Wine (окно Wine),
//! загрузка установщика SteamSetup.exe.

use std::fs;
use std::path::Path;
use std::process::Command;
use std::sync::mpsc::{self, Receiver, TryRecvError};

use lumen_ui::{Canvas, Rect};

use crate::fonts::Fonts;
use crate::icons;
use crate::keys::{KeyEvent, KEY_BACKSPACE, KEY_DOWN, KEY_ENTER, KEY_ESC, KEY_UP};
use crate::theme::*;
use crate::ui;

const LIB_DIR: &str = "/root/.config/lumen";
const LIB_FILE: &str = "/root/.config/lumen/steam-games.tsv";
const STEAM_URL: &str = "https://cdn.akamai.steamstatic.com/client/installer/SteamSetup.exe";
const DOWNLOAD_DIR: &str = "/home/user/Downloads";
const ROW_H: i32 = 48;
const HEADER_H: i32 = 64;
const SIDEBAR_W: i32 = 272;

#[derive(Clone)]
pub struct Game {
    pub name: String,
    pub path: String,
}

enum Msg {
    SteamDownloaded(Result<String, String>),
}

pub struct SteamApp {
    pub games: Vec<Game>,
    pub sel: Option<usize>,
    pub input: String,
    pub input_focus: bool,
    pub notice: String,
    pub wine_request: Option<String>,
    rx: Option<Receiver<Msg>>,
    downloading: bool,
    download_status: String,
    scroll: i32,
}

fn format_size(n: u64) -> String {
    let f = n as f64;
    if f < 1024.0 * 1024.0 {
        format!("{:.0} КБ", f / 1024.0)
    } else if f < 1024.0 * 1024.0 * 1024.0 {
        format!("{:.1} МБ", f / (1024.0 * 1024.0))
    } else {
        format!("{:.2} ГБ", f / (1024.0 * 1024.0 * 1024.0))
    }
}

fn name_from_path(path: &str) -> String {
    let stem = Path::new(path)
        .file_stem()
        .map(|s| s.to_string_lossy().to_string())
        .unwrap_or_else(|| "Игра".to_string());
    if stem.eq_ignore_ascii_case("steamsetup") {
        "Steam Setup".to_string()
    } else if stem.eq_ignore_ascii_case("steam") {
        "Steam".to_string()
    } else if stem.is_empty() {
        "Игра".to_string()
    } else {
        stem
    }
}

/// Ищет установленный Steam в префиксе Wine (/home/user/.wine).
fn installed_steam_path() -> Option<String> {
    let candidates = [
        "/home/user/.wine/drive_c/Program Files (x86)/Steam/steam.exe",
        "/home/user/.wine/drive_c/Program Files/Steam/steam.exe",
        "/home/user/.wine/drive_c/Steam/steam.exe",
        "/home/user/.wine/drive_c/Games/Steam/steam.exe",
    ];
    for c in candidates {
        if Path::new(c).exists() {
            return Some(c.to_string());
        }
    }
    None
}

fn load_library() -> Vec<Game> {
    let mut out = Vec::new();
    if let Ok(s) = fs::read_to_string(LIB_FILE) {
        for line in s.lines() {
            let mut parts = line.splitn(2, '\t');
            let name = parts.next().unwrap_or("").trim().to_string();
            let path = parts.next().unwrap_or("").trim().to_string();
            if !path.is_empty() && !out.iter().any(|g: &Game| g.path == path) {
                out.push(Game {
                    name: if name.is_empty() { name_from_path(&path) } else { name },
                    path,
                });
            }
        }
    }
    out
}

fn save_library(games: &[Game]) {
    let _ = fs::create_dir_all(LIB_DIR);
    let mut out = String::new();
    for g in games {
        out.push_str(&g.name.replace('\t', " "));
        out.push('\t');
        out.push_str(&g.path);
        out.push('\n');
    }
    let _ = fs::write(LIB_FILE, out);
}

fn scan_games() -> Vec<Game> {
    let dirs = [
        "/home/user/Desktop",
        "/home/user/Downloads",
        "/home/user/Documents",
        "/home/user/Games",
        "/home/user/games",
        "/home/user/steamapps",
        "/home/user/steamapps/common",
        "/root/Desktop",
        "/root/Downloads",
        "/root/Documents",
        "/root/Games",
        "/root/steamapps",
        "/root/steamapps/common",
        "/usr/lumen/games",
        "/opt/games",
    ];
    let mut out: Vec<Game> = Vec::new();
    let mut push_dir = |dir: &str, deep: bool, out: &mut Vec<Game>| {
        let Ok(rd) = fs::read_dir(dir) else { return };
        let mut entries: Vec<_> = rd.flatten().collect();
        entries.sort_by_key(|e| e.file_name());
        for e in entries {
            let path = e.path();
            let display = path.to_string_lossy().to_string();
            if path.is_file() {
                let is_exe = path
                    .extension()
                    .map(|x| x.eq_ignore_ascii_case("exe"))
                    .unwrap_or(false);
                if is_exe && !out.iter().any(|g| g.path == display) {
                    out.push(Game { name: name_from_path(&display), path: display });
                }
            } else if path.is_dir() && deep {
                if let Ok(rd2) = fs::read_dir(&path) {
                    for e2 in rd2.flatten() {
                        let p2 = e2.path();
                        if p2.is_file() {
                            let is_exe = p2
                                .extension()
                                .map(|x| x.eq_ignore_ascii_case("exe"))
                                .unwrap_or(false);
                            let d2 = p2.to_string_lossy().to_string();
                            if is_exe && !out.iter().any(|g| g.path == d2) {
                                out.push(Game { name: name_from_path(&d2), path: d2 });
                            }
                        }
                    }
                }
            }
        }
    };
    for d in dirs {
        push_dir(d, d.ends_with("steamapps"), &mut out);
    }
    out
}

fn launch_download() -> Msg {
    let _ = fs::create_dir_all(DOWNLOAD_DIR);
    let out_path = format!("{}/SteamSetup.exe", DOWNLOAD_DIR);
    let r = Command::new("/bin/busybox")
        .arg("timeout")
        .arg("120")
        .arg("/usr/bin/curl")
        .args([
            "-sS",
            "-L",
            "--max-time",
            "110",
            "--max-filesize",
            "80000000",
            "-A",
            "Mozilla/5.0 (X11; Linux x86_64) LumenSteam/1.0",
            "-o",
            &out_path,
            STEAM_URL,
        ])
        .env("PATH", "/usr/local/bin:/usr/bin:/bin")
        .env("HOME", "/root")
        .stdin(std::process::Stdio::null())
        .output();
    match r {
        Ok(o) => {
            if o.status.success() {
                let size = fs::metadata(&out_path).map(|m| m.len()).unwrap_or(0);
                if size > 100_000 {
                    Msg::SteamDownloaded(Ok(out_path))
                } else {
                    Msg::SteamDownloaded(Err(format!("файл слишком мал ({} байт)", size)))
                }
            } else {
                let err = String::from_utf8_lossy(&o.stderr).trim().to_string();
                let msg = {
                    let mut lines: Vec<&str> = err.lines().filter(|l| !l.trim().is_empty()).collect();
                    if lines.len() > 2 {
                        lines = lines.split_off(lines.len() - 2);
                    }
                    lines.join(" | ")
                };
                Msg::SteamDownloaded(Err(if msg.is_empty() {
                    format!("curl: {}", o.status)
                } else {
                    format!("curl: {}", msg)
                }))
            }
        }
        Err(e) => Msg::SteamDownloaded(Err(format!("запуск curl: {}", e))),
    }
}

impl SteamApp {
    pub fn new() -> SteamApp {
        let mut games = load_library();
        if let Some(p) = installed_steam_path() {
            if !games.iter().any(|g| g.path == p) {
                games.push(Game { name: "Steam".to_string(), path: p });
            }
        }
        let n = games.len();
        let sel = if n > 0 { Some(0) } else { None };
        SteamApp {
            games,
            sel,
            input: String::new(),
            input_focus: false,
            notice: format!("Wine 10.19 · Xvfb :99 · игр в библиотеке: {}", n),
            wine_request: None,
            rx: None,
            downloading: false,
            download_status: String::new(),
            scroll: 0,
        }
    }

    pub fn title(&self) -> String {
        "Steam".to_string()
    }

    fn add_game(&mut self, path: &str) {
        let path = path.trim().trim_matches('"').to_string();
        if path.is_empty() {
            return;
        }
        if let Some(pos) = self.games.iter().position(|g| g.path == path) {
            self.sel = Some(pos);
            self.notice = format!("Уже в библиотеке: {}", self.games[pos].name);
            return;
        }
        let name = name_from_path(&path);
        self.games.push(Game { name: name.clone(), path });
        self.sel = Some(self.games.len() - 1);
        save_library(&self.games);
        crate::klog(&format!("steam: добавлена игра {}", name));
        self.notice = format!("Добавлено: {}", name);
    }

    fn rescan(&mut self) {
        let found = scan_games();
        let mut added = 0usize;
        for g in found {
            if !self.games.iter().any(|x| x.path == g.path) {
                self.games.push(g);
                added += 1;
            }
        }
        if let Some(p) = installed_steam_path() {
            if !self.games.iter().any(|g| g.path == p) {
                self.games.push(Game { name: "Steam".to_string(), path: p });
                added += 1;
            }
        }
        if self.sel.is_none() && !self.games.is_empty() {
            self.sel = Some(0);
        }
        save_library(&self.games);
        self.notice = if added > 0 {
            format!("Найдено и добавлено игр: {} (всего {})", added, self.games.len())
        } else {
            format!("Новых игр не найдено (в библиотеке {})", self.games.len())
        };
        crate::klog(&format!("steam: {}", self.notice));
    }

    fn launch_selected(&mut self) {
        let Some(i) = self.sel else {
            self.notice = "Выберите игру в библиотеке".to_string();
            return;
        };
        let Some(g) = self.games.get(i) else { return };
        if !Path::new(&g.path).exists() {
            self.notice = format!("Файл не найден: {}", g.path);
            return;
        }
        self.notice = format!("Запуск через Wine: {}", g.name);
        self.wine_request = Some(g.path.clone());
    }

    fn remove_selected(&mut self) {
        let Some(i) = self.sel else { return };
        if i < self.games.len() {
            let g = self.games.remove(i);
            save_library(&self.games);
            if self.games.is_empty() {
                self.sel = None;
            } else if i >= self.games.len() {
                self.sel = Some(self.games.len() - 1);
            }
            self.notice = format!("Убрано из библиотеки: {}", g.name);
        }
    }

    /// Открыть установленный Steam (steam.exe в префиксе Wine), иначе — запустить Steam Setup.
    fn open_steam(&mut self) {
        if let Some(p) = installed_steam_path() {
            if !self.games.iter().any(|g| g.path == p) {
                self.games.push(Game { name: "Steam".to_string(), path: p.clone() });
                save_library(&self.games);
            }
            if let Some(pos) = self.games.iter().position(|g| g.path == p) {
                self.sel = Some(pos);
            }
            self.notice = "Открываю Steam через Wine…".to_string();
            crate::klog("steam: открываю установленный Steam");
            self.wine_request = Some(p);
            return;
        }
        let setup = format!("{}/SteamSetup.exe", DOWNLOAD_DIR);
        if Path::new(&setup).exists() {
            if !self.games.iter().any(|g| g.path == setup) {
                self.games.push(Game { name: "Steam Setup".to_string(), path: setup.clone() });
                save_library(&self.games);
            }
            if let Some(pos) = self.games.iter().position(|g| g.path == setup) {
                self.sel = Some(pos);
            }
            self.notice = "Steam ещё не установлен — открываю Steam Setup".to_string();
            self.wine_request = Some(setup);
        } else {
            self.notice = "Steam не установлен: нажмите «Установить Steam»".to_string();
        }
    }

    fn install_steam(&mut self) {
        if self.downloading {
            return;
        }
        self.downloading = true;
        self.download_status = "Загрузка SteamSetup.exe…".to_string();
        self.notice = "Загрузка установщика Steam (curl)…".to_string();
        let (tx, rx) = mpsc::channel();
        std::thread::spawn(move || {
            let msg = std::panic::catch_unwind(launch_download).unwrap_or_else(|_| {
                Msg::SteamDownloaded(Err("внутренняя ошибка загрузки".to_string()))
            });
            let _ = tx.send(msg);
        });
        self.rx = Some(rx);
        crate::klog("steam: старт загрузки SteamSetup.exe");
    }

    pub fn poll(&mut self) -> bool {
        let mut changed = false;
        // Steam мог установиться после запуска Steam Setup — подхватываем steam.exe из префикса Wine.
        if let Some(p) = installed_steam_path() {
            if !self.games.iter().any(|g| g.path == p) {
                self.add_game(&p);
                self.notice = "Steam установлен — нажмите «Открыть Steam» или «Запустить»".to_string();
                crate::klog("steam: обнаружен установленный Steam");
                changed = true;
            }
        }
        let received = self.rx.as_ref().map(|rx| rx.try_recv());
        match received {
            Some(Ok(Msg::SteamDownloaded(res))) => {
                self.downloading = false;
                self.rx = None;
                match res {
                    Ok(path) => {
                        self.download_status.clear();
                        self.add_game(&path);
                        self.notice = "SteamSetup.exe загружен — запускаю установщик (Wine)…".to_string();
                        crate::klog("steam: SteamSetup.exe загружен, запуск установщика");
                        // Сразу открываем мастер установки, чтобы не искать, как его запустить.
                        self.launch_selected();
                    }
                    Err(e) => {
                        self.download_status.clear();
                        self.notice = format!("Не удалось скачать Steam: {}", e);
                        crate::klog(&format!("steam: ошибка загрузки: {}", e));
                    }
                }
                true
            }
            Some(Err(TryRecvError::Disconnected)) => {
                self.downloading = false;
                self.rx = None;
                self.download_status.clear();
                self.notice = "Загрузка прервана".to_string();
                true
            }
            _ => changed,
        }
    }

    fn header_rect(area: Rect) -> Rect {
        Rect::new(area.x, area.y, area.w, HEADER_H)
    }
    fn sidebar_rect(area: Rect) -> Rect {
        Rect::new(area.x, area.y + HEADER_H, SIDEBAR_W.min(area.w / 3), area.h - HEADER_H)
    }
    fn main_rect(area: Rect) -> Rect {
        let sb = Self::sidebar_rect(area);
        Rect::new(sb.right(), area.y + HEADER_H, area.w - sb.w, area.h - HEADER_H)
    }
    fn row_rect(area: Rect, vis: usize) -> Rect {
        let sb = Self::sidebar_rect(area);
        Rect::new(sb.x + 8, sb.y + 40 + vis as i32 * ROW_H, sb.w - 16, ROW_H - 6)
    }
    fn btn_launch(area: Rect) -> Rect {
        let m = Self::main_rect(area);
        Rect::new(m.x + 24, m.y + 118, 176, 40)
    }
    fn btn_remove(area: Rect) -> Rect {
        let m = Self::main_rect(area);
        Rect::new(m.x + 212, m.y + 120, 190, 36)
    }
    fn input_rect(area: Rect) -> Rect {
        let m = Self::main_rect(area);
        let y = area.bottom() - 148;
        Rect::new(m.x + 24, y + 22, m.w - 48 - 120, 36)
    }
    fn btn_add(area: Rect) -> Rect {
        let m = Self::main_rect(area);
        let y = area.bottom() - 148;
        Rect::new(m.right() - 24 - 108, y + 22, 108, 36)
    }
    fn btn_scan(area: Rect) -> Rect {
        let m = Self::main_rect(area);
        let y = area.bottom() - 148;
        Rect::new(m.x + 24, y + 70, 200, 36)
    }
    fn btn_install(area: Rect) -> Rect {
        let m = Self::main_rect(area);
        let y = area.bottom() - 148;
        Rect::new(m.x + 236, y + 70, 200, 36)
    }
    fn btn_open_steam(area: Rect) -> Rect {
        let m = Self::main_rect(area);
        let y = area.bottom() - 148;
        Rect::new(m.x + 448, y + 70, 176, 36)
    }

    fn visible_rows(&self, area: Rect) -> usize {
        let sb = Self::sidebar_rect(area);
        (((sb.h - 40 - 8) / ROW_H).max(1)) as usize
    }

    pub fn on_click(&mut self, x: i32, y: i32, area: Rect, _fonts: &Fonts) {
        // сайдбар: выбор игры
        let vis = self.visible_rows(area);
        for i in 0..vis {
            let gi = self.scroll as usize + i;
            if gi >= self.games.len() {
                break;
            }
            if Self::row_rect(area, i).contains(x, y) {
                self.sel = Some(gi);
                self.input_focus = false;
                return;
            }
        }
        if Self::input_rect(area).contains(x, y) {
            self.input_focus = true;
            return;
        }
        self.input_focus = false;
        if Self::btn_add(area).contains(x, y) {
            let p = self.input.clone();
            if !p.trim().is_empty() {
                self.add_game(&p);
                self.input.clear();
            }
            return;
        }
        if Self::btn_scan(area).contains(x, y) {
            self.rescan();
            return;
        }
        if Self::btn_install(area).contains(x, y) {
            self.install_steam();
            return;
        }
        if Self::btn_open_steam(area).contains(x, y) {
            self.open_steam();
            return;
        }
        if self.sel.is_some() {
            if Self::btn_launch(area).contains(x, y) {
                self.launch_selected();
                return;
            }
            if Self::btn_remove(area).contains(x, y) {
                self.remove_selected();
                return;
            }
        }
    }

    pub fn on_key(&mut self, ev: &KeyEvent, _area: Rect) {
        if self.input_focus {
            match ev.code {
                KEY_ESC => {
                    self.input_focus = false;
                }
                KEY_ENTER => {
                    let p = self.input.clone();
                    if !p.trim().is_empty() {
                        self.add_game(&p);
                        self.input.clear();
                    }
                }
                KEY_BACKSPACE => {
                    self.input.pop();
                }
                _ => {
                    if !ev.ctrl && !ev.alt {
                        if let Some(ch) = ev.ch {
                            if self.input.chars().count() < 140 {
                                self.input.push(ch);
                            }
                        }
                    }
                }
            }
            return;
        }
        match ev.code {
            KEY_UP => {
                if let Some(i) = self.sel {
                    self.sel = Some(i.saturating_sub(1));
                } else if !self.games.is_empty() {
                    self.sel = Some(0);
                }
            }
            KEY_DOWN => {
                if let Some(i) = self.sel {
                    if i + 1 < self.games.len() {
                        self.sel = Some(i + 1);
                    }
                } else if !self.games.is_empty() {
                    self.sel = Some(0);
                }
            }
            KEY_ENTER => self.launch_selected(),
            _ => {}
        }
    }

    pub fn on_wheel(&mut self, delta: i32, area: Rect) {
        let vis = self.visible_rows(area) as i32;
        let max_s = (self.games.len() as i32 - vis).max(0);
        if delta > 0 {
            self.scroll = (self.scroll - 1).clamp(0, max_s);
        } else if delta < 0 {
            self.scroll = (self.scroll + 1).clamp(0, max_s);
        }
    }

    pub fn draw(&mut self, c: &mut Canvas, fonts: &Fonts, area: Rect, mouse: Option<(i32, i32)>) {
        if area.w < 480 || area.h < 320 {
            return;
        }
        let hov = |r: Rect| matches!(mouse, Some((mx, my)) if r.contains(mx, my));
        c.fill_rect(area.x, area.y, area.w, area.h, BG1);

        // ---------- шапка в стиле Steam ----------
        let hd = Self::header_rect(area);
        c.fill_rect(hd.x, hd.y, hd.w, hd.h, 0x0E1B2C);
        c.fill_rect(hd.x, hd.y, hd.w, 2, 0x1F3A5F);
        c.fill_rect(hd.x, hd.bottom() - 1, hd.w, 1, BORDER_SOFT);
        icons::steam_icon(c, hd.x as f32 + 36.0, hd.y as f32 + 32.0, 30.0);
        fonts.f22b.draw_clip(c, hd.x + 66, hd.y + 10, "STEAM", 0xEAF4FF, Some(hd));
        fonts.f13.draw_clip(
            c,
            hd.x + 67,
            hd.y + 38,
            "Игровой лаунчер Lumen OS · запуск .exe через Wine",
            TEXT_DIM,
            Some(hd),
        );
        // индикатор Wine справа
        let chip = Rect::new(hd.right() - 190, hd.y + 20, 172, 26);
        c.round_rect(chip, 13.0, 0x12283E);
        c.circle(chip.x as f32 + 14.0, chip.y as f32 + 13.0, 4.0, MINT);
        fonts.f13.draw_clip(c, chip.x + 26, chip.y + (26 - fonts.f13.line_height) / 2, "Wine 10.19 · Xvfb :99", 0xBFE3D2, Some(chip));

        // ---------- библиотека ----------
        let sb = Self::sidebar_rect(area);
        c.fill_rect(sb.x, sb.y, sb.w, sb.h, 0x0B1524);
        c.fill_rect(sb.right() - 1, sb.y, 1, sb.h, BORDER_SOFT);
        fonts.f13b.draw_clip(
            c,
            sb.x + 14,
            sb.y + 12,
            &format!("БИБЛИОТЕКА · {}", self.games.len()),
            TEXT_MUTE,
            Some(sb),
        );
        let vis = self.visible_rows(area);
        let max_s = (self.games.len() as i32 - vis as i32).max(0);
        self.scroll = self.scroll.clamp(0, max_s);
        if self.games.is_empty() {
            fonts.f15.draw_clip(c, sb.x + 14, sb.y + 62, "Библиотека пуста", TEXT_DIM, Some(sb));
            fonts.f13.draw_clip(c, sb.x + 14, sb.y + 88, "Нажмите «Сканировать папки»", TEXT_MUTE, Some(sb));
            fonts.f13.draw_clip(c, sb.x + 14, sb.y + 108, "или добавьте путь к .exe справа.", TEXT_MUTE, Some(sb));
        }
        for i in 0..vis {
            let gi = self.scroll as usize + i;
            if gi >= self.games.len() {
                break;
            }
            let r = Self::row_rect(area, i);
            let g = &self.games[gi];
            let selected = self.sel == Some(gi);
            let hover = hov(r);
            if selected {
                c.round_rect(r, 8.0, 0x1D3556);
                c.fill_rect(r.x, r.y + 6, 3, r.h - 12, ACCENT);
            } else if hover {
                c.round_rect(r, 8.0, SURFACE_2);
            }
            // иконка игры
            let palette = [0x6D9EEF, 0x6FE3B0, 0xF0C36B, 0xF07C7C, 0xB58CFF, 0x59C7F0];
            let hash = g.name.bytes().fold(0usize, |a, b| a.wrapping_add(b as usize));
            let col = palette[hash % palette.len()];
            let ic = Rect::new(r.x + 8, r.y + 7, 28, 28);
            c.round_rect(ic, 7.0, col);
            let letter: String = g.name.chars().next().map(|ch| ch.to_uppercase().to_string()).unwrap_or_else(|| "?".to_string());
            let lw = fonts.f15b.text_width(&letter);
            fonts.f15b.draw_clip(
                c,
                ic.x + (ic.w - lw) / 2,
                ic.y + (ic.h - fonts.f15b.line_height) / 2,
                &letter,
                ACCENT_TEXT,
                Some(ic),
            );
            let name_clip = Rect::new(r.x + 44, r.y + 4, r.w - 50, 20);
            let shown = ui::fit_text(&fonts.f15, &g.name, name_clip.w);
            fonts.f15.draw_clip(c, name_clip.x, name_clip.y, &shown, if selected { TEXT } else { TEXT_DIM }, Some(name_clip));
            let path_short = g.path.rsplit('/').next().unwrap_or(&g.path);
            let shown2 = ui::fit_text(&fonts.f13, path_short, name_clip.w);
            fonts.f13.draw_clip(c, r.x + 44, r.y + 24, &shown2, TEXT_MUTE, Some(Rect::new(r.x + 44, r.y + 22, r.w - 50, 18)));
        }

        // ---------- основная панель ----------
        let m = Self::main_rect(area);
        if let Some(i) = self.sel {
            if let Some(g) = self.games.get(i) {
                let clip = Rect::new(m.x + 24, m.y + 20, m.w - 48, 74);
                let shown = ui::fit_text(&fonts.f30b, &g.name, clip.w);
                fonts.f30b.draw_clip(c, clip.x, clip.y, &shown, TEXT, Some(clip));
                let shown_p = ui::fit_text(&fonts.f13, &g.path, clip.w);
                fonts.f13.draw_clip(c, clip.x, clip.y + 42, &shown_p, TEXT_MUTE, Some(clip));
                let size_txt = match fs::metadata(&g.path) {
                    Ok(md) => format!("{} · Windows .exe · запуск через Wine", format_size(md.len())),
                    Err(_) => "файл не найден на диске · Windows .exe".to_string(),
                };
                let info_clip = Rect::new(m.x + 24, m.y + 94, m.w - 48, 20);
                fonts.f13.draw_clip(c, info_clip.x, info_clip.y, &ui::fit_text(&fonts.f13, &size_txt, info_clip.w), AMBER, Some(info_clip));

                let bl = Self::btn_launch(area);
                ui::button(c, &fonts.f15b, bl, "▶ Запустить", ui::Btn::Primary, hov(bl), true);
                let br = Self::btn_remove(area);
                ui::button(c, &fonts.f13b, br, "Убрать из библиотеки", ui::Btn::Ghost, hov(br), true);
                fonts.f13.draw_clip(
                    c,
                    br.right() + 14,
                    br.y + (br.h - fonts.f13.line_height) / 2,
                    "Enter — запуск",
                    TEXT_MUTE,
                    Some(Rect::new(br.right() + 12, br.y, m.right() - br.right() - 24, br.h)),
                );
            }
        } else {
            fonts.f17.draw_clip(c, m.x + 24, m.y + 28, "Выберите игру слева", TEXT_DIM, Some(m));
            fonts.f13.draw_clip(
                c,
                m.x + 24,
                m.y + 56,
                "Или добавьте путь к .exe внизу — игра появится в библиотеке.",
                TEXT_MUTE,
                Some(Rect::new(m.x + 24, m.y + 54, m.w - 48, 20)),
            );
        }

        // ---------- панель добавления и установки ----------
        let panel_y = area.bottom() - 148;
        c.fill_rect(m.x, panel_y, m.w, 1, BORDER_SOFT);
        let lbl = Rect::new(m.x + 24, panel_y + 4, m.w - 48, 18);
        fonts.f13b.draw_clip(c, lbl.x, lbl.y, "ДОБАВИТЬ ИГРУ ПО ПУТИ К .EXE", TEXT_MUTE, Some(lbl));
        let inp = Self::input_rect(area);
        c.round_rect(inp, 9.0, FIELD);
        c.round_rect_stroke(inp, 9.0, if self.input_focus { ACCENT } else { BORDER }, 1.0);
        let inner = Rect::new(inp.x + 10, inp.y + 1, inp.w - 20, inp.h - 2);
        let ty = inp.y + (inp.h - fonts.f15.line_height) / 2;
        if self.input.is_empty() {
            fonts.f15.draw_clip(c, inner.x, ty, "/home/user/Desktop/game.exe", TEXT_MUTE, Some(inner));
        } else {
            let shown = ui::fit_left(&fonts.f15, &self.input, inner.w - 4);
            fonts.f15.draw_clip(c, inner.x, ty, &shown, TEXT, Some(inner));
            if self.input_focus {
                let w = fonts.f15.text_width(&shown);
                if inner.x + w + 2 < inner.right() - 2 {
                    c.fill_rect(inner.x + w + 2, inp.y + 8, 2, inp.h - 16, ACCENT);
                }
            }
        }
        let ba = Self::btn_add(area);
        ui::button(c, &fonts.f13b, ba, "Добавить", ui::Btn::Primary, hov(ba), !self.input.trim().is_empty());
        let bs = Self::btn_scan(area);
        ui::button(c, &fonts.f13b, bs, "Сканировать папки", ui::Btn::Ghost, hov(bs), true);
        let bi = Self::btn_install(area);
        ui::button(
            c,
            &fonts.f13b,
            bi,
            if self.downloading { "Загрузка…" } else { "Установить Steam" },
            ui::Btn::Ghost,
            hov(bi),
            !self.downloading,
        );
        let bo = Self::btn_open_steam(area);
        ui::button(c, &fonts.f13b, bo, "Открыть Steam", ui::Btn::Primary, hov(bo), true);
        if self.downloading && !self.download_status.is_empty() {
            let clip = Rect::new(bi.right() + 10, bi.y, (bo.x - bi.right() - 16).max(20), bi.h);
            let shown = ui::fit_text(&fonts.f13, &self.download_status, clip.w);
            fonts.f13.draw_clip(c, clip.x, bi.y + (bi.h - fonts.f13.line_height) / 2, &shown, AMBER, Some(clip));
        }
        // статус-строка
        let st = Rect::new(m.x, area.bottom() - 34, m.w, 34);
        c.fill_rect(st.x, st.y, st.w, st.h, PANEL_DARK);
        c.fill_rect(st.x, st.y, st.w, 1, BORDER_SOFT);
        let shown = ui::fit_text(&fonts.f13, &self.notice, st.w - 24);
        fonts.f13.draw_clip(c, st.x + 12, st.y + (st.h - fonts.f13.line_height) / 2, &shown, if self.notice.starts_with("Не удалось") || self.notice.starts_with("Ошибка") { AMBER } else { TEXT_DIM }, Some(st));
    }
}
