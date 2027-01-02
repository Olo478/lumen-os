//! Рабочий стол Lumen: обои, верхняя панель, док, окна, меню питания,
//! обработка мыши и клавиатуры.

use std::time::{Duration, Instant};

use lumen_ui::{Canvas, InputEvent, Rect};

use crate::apps::browser::BrowserApp;
use crate::apps::compat::CompatApp;
use crate::apps::files::{FilesAction, FilesApp};
use crate::apps::graphics::GraphicsApp;
use crate::apps::installer::InstallerApp;
use crate::apps::minecraft::McApp;
use crate::apps::notepad::NotepadApp;
use crate::apps::settings::SettingsApp;
use crate::apps::steam::SteamApp;
use crate::apps::taskmgr::{self, TaskMgrApp};
use crate::apps::updater::UpdateApp;
use crate::apps::wine::WineApp;
use crate::clock;
use crate::fonts::Fonts;
use crate::icons;
use crate::keys::{
    map_char, KeyEvent, KEY_CAPSLOCK, KEY_LEFTALT, KEY_LEFTCTRL, KEY_LEFTSHIFT, KEY_RIGHTALT,
    KEY_RIGHTCTRL, KEY_RIGHTSHIFT,
};
use crate::theme::*;
use crate::ui;

pub const TOPBAR_H: i32 = 32;
pub const TITLE_H: i32 = 40;
const DOCK_TILE: i32 = 56;
const DOCK_SLOT: i32 = 68;
const DOCK_H: i32 = 76;

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum AppId {
    Files,
    Notepad,
    Minecraft,
    Browser,
    Steam,
    Tasks,
    Graphics,
    Compat,
    Settings,
    Updates,
    Installer,
    Wine,
}

/// Слоты дока: приложения, последний слот — Launchpad.
const DOCK_ORDER: [Option<AppId>; 12] = [
    Some(AppId::Files),
    Some(AppId::Notepad),
    Some(AppId::Minecraft),
    Some(AppId::Browser),
    Some(AppId::Steam),
    Some(AppId::Tasks),
    Some(AppId::Graphics),
    Some(AppId::Compat),
    Some(AppId::Settings),
    Some(AppId::Updates),
    Some(AppId::Installer),
    None,
];

pub fn app_name(id: AppId) -> &'static str {
    match id {
        AppId::Files => "Файлы",
        AppId::Notepad => "Блокнот",
        AppId::Minecraft => "Minecraft",
        AppId::Browser => "Браузер",
        AppId::Steam => "Steam",
        AppId::Tasks => "Диспетчер задач",
        AppId::Graphics => "Графика",
        AppId::Compat => "Совместимость",
        AppId::Settings => "Настройки",
        AppId::Updates => "Обновления",
        AppId::Installer => "Установка",
        AppId::Wine => "Wine",
    }
}

pub fn app_desc(id: AppId) -> &'static str {
    match id {
        AppId::Files => "Пакеты, документы, диски",
        AppId::Notepad => "Текст, заметки, правки",
        AppId::Minecraft => "Запуск Java-версии",
        AppId::Browser => "Сайты, HTML, JS, WebGL",
        AppId::Steam => "Игровой лаунчер (Wine)",
        AppId::Tasks => "Процессы, ЦП, память",
        AppId::Graphics => "OpenGL, Vulkan, WebGL",
        AppId::Compat => "Пакеты .deb и .exe",
        AppId::Settings => "Сеть, Wi-Fi, обои",
        AppId::Updates => "Центр обновлений Lumen OS",
        AppId::Installer => "Установить Lumen OS на диск",
        AppId::Wine => "Windows-программы (Wine)",
    }
}

pub fn draw_app_icon(c: &mut Canvas, id: AppId, cx: f32, cy: f32, s: f32) {
    match id {
        AppId::Files => icons::folder(c, cx, cy, s * 0.72),
        AppId::Notepad => icons::notepad_icon(c, cx, cy, s * 0.68),
        AppId::Minecraft => icons::minecraft_icon(c, cx, cy, s * 0.74),
        AppId::Browser => icons::browser_icon(c, cx, cy, s),
        AppId::Steam => icons::steam_icon(c, cx, cy, s),
        AppId::Tasks => icons::tasks_icon(c, cx, cy, s),
        AppId::Graphics => icons::graphics_icon(c, cx, cy, s),
        AppId::Compat => icons::compat_icon(c, cx, cy, s),
        AppId::Settings => icons::settings_icon(c, cx, cy, s),
        AppId::Updates => icons::update_icon(c, cx, cy, s),
        AppId::Installer => icons::installer_icon(c, cx, cy, s),
        AppId::Wine => icons::compat_icon(c, cx, cy, s),
    }
}

pub enum AppState {
    Files(FilesApp),
    Notepad(NotepadApp),
    Minecraft(McApp),
    Browser(BrowserApp),
    Steam(SteamApp),
    Tasks(TaskMgrApp),
    Graphics(GraphicsApp),
    Compat(CompatApp),
    Settings(SettingsApp),
    Updates(UpdateApp),
    Installer(InstallerApp),
    Wine(WineApp),
}

#[derive(Clone, Copy)]
struct WinAnim {
    from: Rect,
    to: Rect,
    start: Instant,
    dur_ms: u64,
    /// По завершении свернуть окно (жёлтая кнопка).
    hide: bool,
}

pub struct Win {
    pub rect: Rect,
    pub state: AppState,
    pub id: AppId,
    pub minimized: bool,
    /// Сохранённый размер до разворачивания (зелёная кнопка).
    pub saved: Option<Rect>,
    /// Настоящий размер окна до сворачивания в док: после анимации `rect`
    /// становится маленьким прямоугольником у дока, а вернуться окно должно сюда.
    restore_rect: Option<Rect>,
    /// Текущая анимация окна (открытие, сворачивание, разворачивание).
    anim: Option<WinAnim>,
}

impl Win {
    fn title(&self) -> String {
        match &self.state {
            AppState::Files(_) => "Файлы".to_string(),
            AppState::Notepad(n) => n.title(),
            AppState::Minecraft(_) => "Minecraft Launcher".to_string(),
            AppState::Browser(b) => b.title(),
            AppState::Steam(s) => s.title(),
            AppState::Tasks(_) => "Диспетчер задач".to_string(),
            AppState::Graphics(g) => g.title(),
            AppState::Compat(c) => c.title(),
            AppState::Settings(_) => "Настройки".to_string(),
            AppState::Updates(_) => "Центр обновлений".to_string(),
            AppState::Installer(_) => "Установка Lumen OS".to_string(),
            AppState::Wine(w) => w.title(),
        }
    }
}

struct Drag {
    id: AppId,
    off_x: i32,
    off_y: i32,
}

pub struct Desktop {
    pub w: i32,
    pub h: i32,
    pub canvas: Canvas,
    pub fonts: Fonts,
    pub windows: Vec<Win>,
    /// Целевая позиция курсора (последнее событие мыши) — для событий и наведения.
    pub cursor_x: i32,
    pub cursor_y: i32,
    /// Фактическая (анимированная) позиция курсора для отрисовки.
    pub cursor_dx: f32,
    pub cursor_dy: f32,
    /// Время последнего шага кадра (для dt анимаций).
    last_frame: Instant,
    /// Плавное увеличение плиток дока под курсором (0..1 для каждого слота).
    dock_hover: Vec<f32>,
    pub mouse_down: bool,
    drag: Option<Drag>,
    pub ru: bool,
    pub caps: bool,
    pub shift: bool,
    pub ctrl: bool,
    pub alt: bool,
    pub power_menu: bool,
    /// Панель управления (меню Apple-стиля) раскрыта.
    pub control_menu: bool,
    /// Launchpad (все приложения сеткой) открыт.
    pub launchpad: bool,
    pub blink_phase: bool,
    pub time_text: String,
    pub date_text: String,
    last_click: Option<(Instant, i32, i32)>,
    /// Индекс выбранных обоев из `crate::wallpaper::WALLPAPERS`.
    pub wallpaper: usize,
    /// Надпись-метка на обоях (например «123» в обновлении 1.2.1).
    wallpaper_tag: String,
    bg_cache: Vec<u32>,
    /// Кадр сцены без курсора (для быстрого восстановления пикселей под курсором).
    scene: Vec<u32>,
    /// Где курсор был нарисован в последний раз.
    cursor_drawn: Option<(i32, i32)>,
    /// Курсор сдвинулся, но сцена не изменилась — достаточно перерисовать курсор.
    pub cursor_pending: bool,
    /// Ярлыки рабочего стола (.shortcut в /home/user/Desktop).
    shortcuts: Vec<Shortcut>,
    shortcuts_mtime: Option<std::time::SystemTime>,
    shortcut_sel: Option<usize>,
    /// Диалог выбора приложения для ярлыка.
    shortcut_chooser: bool,
    /// Контекстное меню рабочего стола: (x, y, индекс ярлыка под курсором).
    ctx_menu: Option<(i32, i32, Option<usize>)>,
    /// Отложенный запуск .LOEF-файла (выполняется в главном цикле оболочки).
    loef_pending: Option<String>,
    /// Видимое сообщение об ошибке запуска (например, .LOEF) и время показа.
    error_notice: Option<(String, Instant)>,
}

// ---------------------------------------------------------------- ярлыки ----

const DESKTOP_DIR: &str = "/home/user/Desktop";
const SC_CELL_W: i32 = 104;
const SC_CELL_H: i32 = 108;

#[derive(Clone)]
struct Shortcut {
    name: String,
    /// "app:<ключ>" или "file:<путь>"
    target: String,
    file: String,
    is_app: bool,
    app: Option<AppId>,
    path: String,
}

fn app_key(id: AppId) -> &'static str {
    match id {
        AppId::Files => "files",
        AppId::Notepad => "notepad",
        AppId::Minecraft => "minecraft",
        AppId::Browser => "browser",
        AppId::Steam => "steam",
        AppId::Tasks => "tasks",
        AppId::Graphics => "graphics",
        AppId::Compat => "compat",
        AppId::Settings => "settings",
        AppId::Updates => "updates",
        AppId::Installer => "installer",
        AppId::Wine => "wine",
    }
}

fn app_from_key(k: &str) -> Option<AppId> {
    match k {
        "files" => Some(AppId::Files),
        "notepad" => Some(AppId::Notepad),
        "minecraft" => Some(AppId::Minecraft),
        "browser" => Some(AppId::Browser),
        "steam" => Some(AppId::Steam),
        "tasks" => Some(AppId::Tasks),
        "graphics" => Some(AppId::Graphics),
        "compat" => Some(AppId::Compat),
        "settings" => Some(AppId::Settings),
        "updates" => Some(AppId::Updates),
        "installer" => Some(AppId::Installer),
        "wine" => Some(AppId::Wine),
        _ => None,
    }
}

fn sanitize_shortcut_name(name: &str) -> String {
    let s: String = name
        .chars()
        .map(|c| {
            if matches!(c, '/' | '\\' | ':' | '*' | '?' | '"' | '<' | '>' | '|') || (c as u32) < 32 {
                ' '
            } else {
                c
            }
        })
        .collect();
    let t = s.trim().trim_end_matches(".shortcut").trim().to_string();
    if t.is_empty() {
        "Ярлык".to_string()
    } else {
        t
    }
}

/// Создаёт файл ярлыка в /home/user/Desktop; возвращает путь к файлу.
pub fn create_shortcut_file(name: &str, target: &str) -> Result<String, String> {
    let _ = std::fs::create_dir_all(DESKTOP_DIR);
    let base = sanitize_shortcut_name(name);
    let mut cand = format!("{}/{}.shortcut", DESKTOP_DIR, base);
    let mut n = 2;
    loop {
        if let Ok(s) = std::fs::read_to_string(&cand) {
            if !s.lines().any(|l| l.trim() == format!("target={}", target)) {
                cand = format!("{}/{} {}.shortcut", DESKTOP_DIR, base, n);
                n += 1;
                if n > 99 {
                    return Err("слишком много ярлыков с таким именем".to_string());
                }
                continue;
            }
        }
        break;
    }
    let content = format!("name={}\ntarget={}\n", base, target);
    std::fs::write(&cand, content).map_err(|e| format!("запись ярлыка: {}", e))?;
    Ok(cand)
}

fn shortcuts_dir_mtime() -> Option<std::time::SystemTime> {
    std::fs::metadata(DESKTOP_DIR).and_then(|m| m.modified()).ok()
}

fn load_shortcuts() -> Vec<Shortcut> {
    let mut out: Vec<Shortcut> = Vec::new();
    let Ok(rd) = std::fs::read_dir(DESKTOP_DIR) else { return out };
    let mut files: Vec<std::path::PathBuf> = rd
        .flatten()
        .map(|e| e.path())
        .filter(|p| {
            p.extension()
                .map(|x| x.eq_ignore_ascii_case("shortcut"))
                .unwrap_or(false)
        })
        .collect();
    files.sort();
    for p in files {
        let Ok(s) = std::fs::read_to_string(&p) else { continue };
        let mut name = String::new();
        let mut target = String::new();
        for line in s.lines() {
            if let Some(v) = line.strip_prefix("name=") {
                name = v.trim().to_string();
            } else if let Some(v) = line.strip_prefix("target=") {
                target = v.trim().to_string();
            }
        }
        if name.is_empty() {
            name = p
                .file_stem()
                .map(|x| x.to_string_lossy().to_string())
                .unwrap_or_else(|| "Ярлык".to_string());
        }
        let is_app = target.starts_with("app:");
        let app = target.strip_prefix("app:").and_then(app_from_key);
        let path = target.strip_prefix("file:").unwrap_or("").to_string();
        if is_app && app.is_none() {
            continue;
        }
        if !is_app && path.is_empty() {
            continue;
        }
        out.push(Shortcut {
            name,
            target,
            file: p.to_string_lossy().to_string(),
            is_app,
            app,
            path,
        });
    }
    out
}

/// Центры кнопок окна (слева, как в macOS): закрыть, свернуть, развернуть.
fn traffic_centers(rect: Rect) -> [(i32, i32); 3] {
    let cy = rect.y + TITLE_H / 2;
    [
        (rect.x + 22, cy),
        (rect.x + 40, cy),
        (rect.x + 58, cy),
    ]
}

impl Desktop {
    pub fn new(w: i32, h: i32) -> Desktop {
        let wallpaper_tag = crate::wallpaper::wallpaper_tag();
        let bg_cache = crate::wallpaper::build_tagged(w, h, 0, &wallpaper_tag);
        let mut d = Desktop {
            w,
            h,
            canvas: Canvas::new(w, h),
            fonts: Fonts::new(),
            windows: Vec::new(),
            cursor_x: w / 2,
            cursor_y: h / 2,
            cursor_dx: (w / 2) as f32,
            cursor_dy: (h / 2) as f32,
            last_frame: Instant::now(),
            dock_hover: vec![0.0; DOCK_ORDER.len()],
            mouse_down: false,
            drag: None,
            ru: true,
            caps: false,
            shift: false,
            ctrl: false,
            alt: false,
            power_menu: false,
            control_menu: false,
            launchpad: false,
            blink_phase: true,
            time_text: String::new(),
            date_text: String::new(),
            last_click: None,
            wallpaper: 0,
            wallpaper_tag,
            bg_cache,
            scene: vec![0; (w * h) as usize],
            cursor_drawn: None,
            cursor_pending: false,
            shortcuts: load_shortcuts(),
            shortcuts_mtime: shortcuts_dir_mtime(),
            shortcut_sel: None,
            shortcut_chooser: false,
            ctx_menu: None,
            loef_pending: None,
            error_notice: None,
        };
        d.update_clock();
        d
    }

    /// Показывает заметное сообщение об ошибке на рабочем столе на 12 секунд.
    pub fn show_error(&mut self, text: String) {
        self.error_notice = Some((text, Instant::now()));
    }

    /// Забирает отложенный запрос на запуск .LOEF (если пользователь открыл его
    /// двойным кликом в «Файлах» или по ярлыку рабочего стола).
    pub fn take_loef_pending(&mut self) -> Option<String> {
        self.loef_pending.take()
    }

    pub fn update_clock(&mut self) {
        let now = clock::now_local();
        self.time_text = clock::fmt_hhmm(now);
        self.date_text = clock::fmt_date_full(now);
    }

    // ---------- геометрия ----------
    fn dock_rect(&self) -> Rect {
        let total_w = DOCK_ORDER.len() as i32 * DOCK_SLOT + 20;
        Rect::new(
            (self.w - total_w) / 2,
            self.h - DOCK_H - 8,
            total_w,
            DOCK_H,
        )
    }

    fn dock_tile_rect(&self, i: usize) -> Rect {
        let d = self.dock_rect();
        Rect::new(
            d.x + 10 + i as i32 * DOCK_SLOT + (DOCK_SLOT - DOCK_TILE) / 2,
            d.y + 6,
            DOCK_TILE,
            DOCK_TILE,
        )
    }

    fn dock_index_at(&self, x: i32, y: i32) -> Option<usize> {
        for i in 0..DOCK_ORDER.len() {
            if self.dock_tile_rect(i).contains(x, y) {
                return Some(i);
            }
        }
        None
    }

    fn menu_btn_rect(&self) -> Rect {
        Rect::new(8, 4, 26, 24)
    }
    fn app_menu_btn(&self) -> Rect {
        Rect::new(40, 4, 130, 24)
    }
    fn power_btn_rect(&self) -> Rect {
        Rect::new(self.w - 36, 4, 28, 24)
    }
    fn layout_pill_rect(&self) -> Rect {
        Rect::new(self.w - 36 - 6 - 40, 5, 40, 22)
    }
    /// Пункты меню-логотипа: О системе, Настройки, Обновления, Совместимость, Launchpad, Создать ярлык, Перезагрузить, Выключить.
    fn control_items(&self) -> Vec<(Rect, &'static str)> {
        let x = 8;
        let y = TOPBAR_H + 4;
        let w = 228;
        let h = 30;
        vec![
            (Rect::new(x, y + 4, w, h), "О системе"),
            (Rect::new(x, y + 4 + 32, w, h), "Настройки"),
            (Rect::new(x, y + 4 + 64, w, h), "Обновления"),
            (Rect::new(x, y + 4 + 96, w, h), "Совместимость"),
            (Rect::new(x, y + 4 + 128, w, h), "Launchpad"),
            (Rect::new(x, y + 4 + 160, w, h), "Создать ярлык"),
            (Rect::new(x, y + 4 + 192, w, h), "Перезагрузить"),
            (Rect::new(x, y + 4 + 224, w, h), "Выключить"),
        ]
    }
    fn control_menu_rect(&self) -> Rect {
        Rect::new(8, TOPBAR_H + 4, 236, 4 + 8 * 32 + 4)
    }
    /// Кнопки окна «О системе».
    fn control_menu_rects(&self) -> (Rect, Rect) {
        let m = self.power_menu_rect();
        (
            Rect::new(m.x + 6, m.y + 6, m.w - 12, 38),
            Rect::new(m.x + 6, m.y + 6 + 40, m.w - 12, 38),
        )
    }
    fn power_menu_rect(&self) -> Rect {
        Rect::new(self.w - 14 - 190, TOPBAR_H + 6, 190, 92)
    }
    fn power_menu_rects(&self) -> (Rect, Rect) {
        let m = self.power_menu_rect();
        (
            Rect::new(m.x + 6, m.y + 6, m.w - 12, 38),
            Rect::new(m.x + 6, m.y + 6 + 40, m.w - 12, 38),
        )
    }

    /// Сетка Launchpad: 6 колонок × 3 ряда.
    fn launchpad_rect(&self) -> Rect {
        Rect::new(0, TOPBAR_H, self.w, self.h - TOPBAR_H)
    }
    fn launchpad_cell(&self, i: usize) -> Rect {
        let lp = self.launchpad_rect();
        let cols = 6;
        let cell_w = 150;
        let cell_h = 132;
        let gap = 24;
        let total_w = cols * cell_w + (cols - 1) * gap;
        let start_x = lp.x + (lp.w - total_w) / 2;
        let start_y = lp.y + 70;
        let cx = start_x + (i as i32 % cols) * (cell_w + gap);
        let cy = start_y + (i as i32 / cols) * (cell_h + gap);
        Rect::new(cx, cy, cell_w, cell_h)
    }
    fn launchpad_header(&self) -> Rect {
        let lp = self.launchpad_rect();
        Rect::new(lp.x + (lp.w - 320) / 2, lp.y + 14, 320, 40)
    }
    fn launchpad_index_at(&self, x: i32, y: i32) -> Option<AppId> {
        for (i, slot) in DOCK_ORDER.iter().enumerate() {
            if let Some(id) = slot {
                if self.launchpad_cell(i).contains(x, y) {
                    return Some(*id);
                }
            }
        }
        None
    }

    fn body_rect(rect: Rect) -> Rect {
        Rect::new(rect.x + 1, rect.y + TITLE_H, rect.w - 2, rect.h - TITLE_H - 1)
    }

    fn default_rect(&self, id: AppId) -> Rect {
        let (w, h) = match id {
            AppId::Files => (860, 560),
            AppId::Notepad => (800, 560),
            AppId::Minecraft => (860, 580),
            AppId::Browser => (900, 620),
            AppId::Steam => (980, 680),
            AppId::Tasks => (860, 600),
            AppId::Graphics => (880, 620),
            AppId::Compat => (880, 580),
            AppId::Settings => (920, 620),
            AppId::Updates => (880, 620),
            AppId::Installer => (900, 620),
            AppId::Wine => (880, 680),
        };
        let avail_h = self.h - TOPBAR_H - 100 - 10;
        let hh = h.min(avail_h.max(360));
        let w = w.min(self.w - 40);
        let x = (self.w - w) / 2;
        let y = TOPBAR_H + 10 + ((avail_h - hh) / 2).max(0);
        Rect::new(x, y, w, hh)
    }

    // ---------- окна ----------
    pub fn win_index(&self, id: AppId) -> Option<usize> {
        self.windows.iter().position(|w| w.id == id)
    }

    /// Плавно «вырастает» новое окно из чуть уменьшенной копии в итоговый размер.
    fn animate_open(&mut self, idx: usize, final_rect: Rect) {
        if let Some(w) = self.windows.get_mut(idx) {
            let fw = (final_rect.w * 94 / 100).max(360).min(final_rect.w);
            let fh = (final_rect.h * 94 / 100).max(260).min(final_rect.h);
            let from = Rect::new(
                final_rect.x + (final_rect.w - fw) / 2,
                final_rect.y + (final_rect.h - fh) / 2 + 12,
                fw,
                fh,
            );
            w.rect = from;
            w.anim = Some(WinAnim {
                from,
                to: final_rect,
                start: Instant::now(),
                dur_ms: 170,
                hide: false,
            });
        }
    }

    fn focus_app(&mut self, id: AppId) -> usize {
        if let Some(pos) = self.win_index(id) {
            let mut w = self.windows.remove(pos);
            let was_min = w.minimized;
            // Окно могло ещё лететь в док (анимация сворачивания не завершена):
            // клик по иконке в доке должен отменить сворачивание и вернуть окно.
            let hiding = w.anim.map(|a| a.hide).unwrap_or(false);
            w.minimized = false;
            if was_min || hiding {
                // восстановление из дока: окно плавно вырастает из точки у дока
                // в сохранённый размер (а не в маленький прямоугольник у дока)
                let target = w.restore_rect.take().unwrap_or(w.rect);
                let from = if was_min {
                    Rect::new(
                        target.x + target.w / 2 - 50,
                        self.h - DOCK_H - 26,
                        100,
                        56,
                    )
                } else {
                    w.rect
                };
                w.rect = from;
                w.anim = Some(WinAnim {
                    from,
                    to: target,
                    start: Instant::now(),
                    dur_ms: 200,
                    hide: false,
                });
            }
            self.windows.push(w);
            self.windows.len() - 1
        } else {
            0
        }
    }

    pub fn open_app(&mut self, id: AppId) {
        if id == AppId::Wine {
            return;
        }
        if self.win_index(id).is_some() {
            self.focus_app(id);
            return;
        }
        let rect = self.default_rect(id);
        let state = match id {
            AppId::Files => AppState::Files(FilesApp::new()),
            AppId::Notepad => AppState::Notepad(NotepadApp::new()),
            AppId::Minecraft => AppState::Minecraft(McApp::new()),
            AppId::Browser => AppState::Browser(BrowserApp::new()),
            AppId::Steam => AppState::Steam(SteamApp::new()),
            AppId::Tasks => AppState::Tasks(TaskMgrApp::new()),
            AppId::Graphics => AppState::Graphics(GraphicsApp::new()),
            AppId::Compat => AppState::Compat(CompatApp::new()),
            AppId::Settings => AppState::Settings(SettingsApp::new(self.wallpaper)),
            AppId::Updates => AppState::Updates(UpdateApp::new()),
            AppId::Installer => AppState::Installer(InstallerApp::new()),
            AppId::Wine => return,
        };
        self.windows.push(Win { rect, state, id, minimized: false, saved: None, restore_rect: None, anim: None });
        let idx = self.windows.len() - 1;
        self.animate_open(idx, rect);
    }

    /// Меняет обои рабочего стола и перестраивает их кэш.
    pub fn set_wallpaper(&mut self, idx: usize) {
        if idx >= crate::wallpaper::WALLPAPERS.len() {
            return;
        }
        self.wallpaper = idx;
        self.bg_cache = crate::wallpaper::build_tagged(self.w, self.h, idx, &self.wallpaper_tag);
        crate::klog(&format!(
            "wallpaper: выбраны обои «{}»",
            crate::wallpaper::WALLPAPERS[idx].name
        ));
    }

    /// Открыть окно Wine с запуском .exe (Xvfb :99 + встроенный Wine 10.19).
    pub fn open_wine_with(&mut self, exe: &str) {
        // Держим только одно окно Wine: предыдущий запуск закрываем (Drop остановит Wine).
        self.windows.retain(|w| w.id != AppId::Wine);
        let rect = self.default_rect(AppId::Wine);
        let app = WineApp::launch(exe);
        self.windows.push(Win {
            rect,
            state: AppState::Wine(app),
            id: AppId::Wine,
            minimized: false,
            saved: None,
            restore_rect: None,
            anim: None,
        });
        crate::klog(&format!("wine: окно открыто для {}", exe));
    }

    /// Открыть центр совместимости и установить пакет .deb.
    pub fn install_deb_with(&mut self, path: &str) {
        let msg = {
            let idx = match self.win_index(AppId::Compat) {
                Some(_) => self.focus_app(AppId::Compat),
                None => {
                    let rect = self.default_rect(AppId::Compat);
                    let app = CompatApp::new();
                    self.windows.push(Win {
                        rect,
                        state: AppState::Compat(app),
                        id: AppId::Compat,
                        minimized: false,
                        saved: None,
                        restore_rect: None,
                        anim: None,
                    });
                    let idx = self.windows.len() - 1;
                    self.animate_open(idx, rect);
                    idx
                }
            };
            if let AppState::Compat(c) = &mut self.windows[idx].state {
                let (ok, msg) = c.install_deb(path);
                (ok, msg)
            } else {
                (false, String::new())
            }
        };
        crate::klog(&format!("compat: {}", msg.1));
    }

    pub fn inspect_exe_with(&mut self, path: &str) {
        let idx = match self.win_index(AppId::Compat) {
            Some(_) => self.focus_app(AppId::Compat),
            None => {
                let rect = self.default_rect(AppId::Compat);
                let app = CompatApp::new();
                self.windows.push(Win {
                    rect,
                    state: AppState::Compat(app),
                    id: AppId::Compat,
                    minimized: false,
                    saved: None,
                    restore_rect: None,
                    anim: None,
                });
                let idx = self.windows.len() - 1;
                self.animate_open(idx, rect);
                idx
            }
        };
        let mut summary = String::new();
        if let AppState::Compat(c) = &mut self.windows[idx].state {
            c.inspect_exe(path);
            summary = c.notice.clone();
        }
        crate::klog(&format!("compat: {}", summary));
    }

    pub fn open_browser_with(&mut self, path: &str) {
        let idx = match self.win_index(AppId::Browser) {
            Some(_) => self.focus_app(AppId::Browser),
            None => {
                let rect = self.default_rect(AppId::Browser);
                let app = BrowserApp::new();
                self.windows.push(Win {
                    rect,
                    state: AppState::Browser(app),
                    id: AppId::Browser,
                    minimized: false,
                    saved: None,
                    restore_rect: None,
                    anim: None,
                });
                let idx = self.windows.len() - 1;
                self.animate_open(idx, rect);
                idx
            }
        };
        if let AppState::Browser(b) = &mut self.windows[idx].state {
            b.open_file(path, true);
        }
    }

    pub fn open_notepad_with(&mut self, path: &str) {
        let idx = self.win_index(AppId::Notepad);
        if let Some(i) = idx {
            if let AppState::Notepad(n) = &mut self.windows[i].state {
                n.open_path(path);
            }
            self.focus_app(AppId::Notepad);
        } else {
            let mut n = NotepadApp::new();
            n.open_path(path);
            let rect = self.default_rect(AppId::Notepad);
            self.windows.push(Win {
                rect,
                state: AppState::Notepad(n),
                id: AppId::Notepad,
                minimized: false,
                saved: None,
                restore_rect: None,
                anim: None,
            });
            let idx = self.windows.len() - 1;
            self.animate_open(idx, rect);
        }
    }

    /// Телепорт курсора из кода на такую же анимированную позицию (после reset).
    fn sync_cursor(&mut self) {
        self.cursor_dx = self.cursor_x as f32;
        self.cursor_dy = self.cursor_y as f32;
    }

    /// Анимация кадра: плавное приближение курсора к цели и док. Возвращает true,
    /// если что-то ещё движется (нужен следующий кадр).
    pub fn animate(&mut self) -> bool {
        let now = Instant::now();
        let dt = now.duration_since(self.last_frame).as_secs_f32().clamp(0.0, 0.05);
        self.last_frame = now;
        let mut active = false;
        let tx = self.cursor_x as f32;
        let ty = self.cursor_y as f32;
        let dx = tx - self.cursor_dx;
        let dy = ty - self.cursor_dy;
        if dx.abs() > 0.05 || dy.abs() > 0.05 {
            // экспоненциальное сглаживание, стабильное при любом dt:
            // при 60 кадрах/с за 16 мс курсор проходит ~55% расстояния до цели
            let k = 1.0 - (-dt * 42.0).exp();
            self.cursor_dx += dx * k;
            self.cursor_dy += dy * k;
            if (tx - self.cursor_dx).abs() < 0.05 && (ty - self.cursor_dy).abs() < 0.05 {
                self.cursor_dx = tx;
                self.cursor_dy = ty;
            }
            active = true;
        } else {
            self.cursor_dx = tx;
            self.cursor_dy = ty;
        }
        if active {
            // Курсор движется: сцену перерисовывать не нужно, обновляем только его.
            self.cursor_pending = true;
            active = false;
        }
        // док: плавно подводим коэффициенты масштаба к 1 для плитки под курсором
        for i in 0..self.dock_hover.len() {
            let r = self.dock_tile_rect(i);
            let on = r.contains(self.cursor_x, self.cursor_y);
            let target = if on { 1.0 } else { 0.0 };
            let cur = self.dock_hover[i];
            if (target - cur).abs() > 0.01 {
                let k = 1.0 - (-dt * 18.0).exp();
                let nv = cur + (target - cur) * k;
                self.dock_hover[i] = if (target - nv).abs() < 0.01 { target } else { nv };
                active = true;
            }
        }
        // окна: анимации открытия / разворачивания / сворачивания
        let mut to_minimize: Vec<AppId> = Vec::new();
        let mut win_moving = false;
        for w in self.windows.iter_mut() {
            if let Some(mut a) = w.anim {
                let t = (now.duration_since(a.start).as_secs_f32() * 1000.0 / a.dur_ms as f32)
                    .clamp(0.0, 1.0);
                // ease-out cubic: быстрый старт, мягкое торможение
                let e = 1.0 - (1.0 - t).powi(3);
                let lerp = |p: i32, q: i32| p as f32 + (q - p) as f32 * e;
                w.rect = Rect::new(
                    lerp(a.from.x, a.to.x).round() as i32,
                    lerp(a.from.y, a.to.y).round() as i32,
                    lerp(a.from.w, a.to.w).round() as i32,
                    lerp(a.from.h, a.to.h).round() as i32,
                );
                if t >= 1.0 {
                    w.rect = a.to;
                    a.hide = a.hide;
                    w.anim = None;
                    if a.hide {
                        w.minimized = true;
                        to_minimize.push(w.id);
                    }
                } else {
                    win_moving = true;
                }
            }
        }
        // свернутые окна уходят в начало списка (под остальные), как раньше
        if !to_minimize.is_empty() {
            for id in to_minimize {
                if let Some(pos) = self.windows.iter().position(|w| w.id == id) {
                    let w = self.windows.remove(pos);
                    self.windows.insert(0, w);
                }
            }
            win_moving = true;
        }
        if win_moving {
            active = true;
        }
        // Сообщение об ошибке гаснет само через 12 секунд.
        if let Some((_, t)) = &self.error_notice {
            if t.elapsed().as_secs_f32() >= 12.0 {
                self.error_notice = None;
                active = true;
            }
        }
        active
    }

    /// Запускает анимацию сворачивания окна в точку дока (жёлтая кнопка).
    fn minimize_window(&mut self, idx: usize) {
        let self_h = self.h;
        let Some(w) = self.windows.get_mut(idx) else { return };
        // Уже сворачивается — повторный клик не нужен.
        if w.anim.map(|a| a.hide).unwrap_or(false) {
            return;
        }
        let from = w.rect;
        // Если окно ещё открывается/разворачивается, целью восстановления
        // должен стать конечный размер текущей анимации, а не промежуточный кадр.
        let restore = match w.anim {
            Some(a) => a.to,
            None => from,
        };
        w.restore_rect = Some(restore);
        let to = Rect::new(
            restore.x + restore.w / 2 - 50,
            self_h - DOCK_H - 26,
            100,
            56,
        );
        w.anim = Some(WinAnim {
            from,
            to,
            start: Instant::now(),
            dur_ms: 190,
            hide: true,
        });
    }

    /// Запускает анимацию разворачивания/восстановления окна.
    fn zoom_window(&mut self, idx: usize, target: Rect) {
        if let Some(w) = self.windows.get_mut(idx) {
            let from = w.rect;
            w.rect = from;
            w.anim = Some(WinAnim {
                from,
                to: target,
                start: Instant::now(),
                dur_ms: 210,
                hide: false,
            });
        }
    }

    fn set_cursor(&mut self, x: i32, y: i32) {
        self.cursor_x = x.clamp(0, self.w - 1);
        self.cursor_y = y.clamp(0, self.h - 1);
        if let Some(d) = &self.drag {
            let (id, ox, oy) = (d.id, d.off_x, d.off_y);
            let cx = self.cursor_x;
            let cy = self.cursor_y;
            if let Some(win) = self.windows.iter_mut().find(|w| w.id == id) {
                win.rect.x = (cx - ox).clamp(-win.rect.w + 140, self.w - 120);
                win.rect.y = (cy - oy).clamp(TOPBAR_H, self.h - 90);
            }
        }
    }

    /// Сигнатура «наведения» в точке. Если при движении курсора она не
    /// изменилась, подсветки интерфейса остались прежними и сцену можно не
    /// перерисовывать (обновляется только курсор).
    fn hover_sig(&self, x: i32, y: i32) -> u64 {
        if y < TOPBAR_H {
            if self.menu_btn_rect().contains(x, y) { return 1; }
            if self.app_menu_btn().contains(x, y) { return 2; }
            if self.layout_pill_rect().contains(x, y) { return 3; }
            if self.power_btn_rect().contains(x, y) { return 4; }
            return 5;
        }
        if self.control_menu {
            for (i, (r, _)) in self.control_items().iter().enumerate() {
                if r.contains(x, y) { return 300 + i as u64; }
            }
            if self.control_menu_rect().contains(x, y) { return 399; }
        }
        if self.power_menu {
            let (r1, r2) = self.power_menu_rects();
            if r1.contains(x, y) { return 400; }
            if r2.contains(x, y) { return 401; }
            if self.power_menu_rect().contains(x, y) { return 402; }
        }
        if let Some(i) = self.dock_index_at(x, y) {
            return 500 + i as u64;
        }
        if self.launchpad {
            for (i, slot) in DOCK_ORDER.iter().enumerate() {
                if slot.is_some() && self.launchpad_cell(i).contains(x, y) {
                    return 100 + i as u64;
                }
            }
            if self.launchpad_header().contains(x, y) { return 200; }
            return 201;
        }
        if self.top_visible_window_at(x, y).is_none() {
            if let Some(i) = self.shortcut_at(x, y) {
                return 600 + i as u64;
            }
            return 699;
        }
        for i in (0..self.windows.len()).rev() {
            if self.windows[i].minimized {
                continue;
            }
            let rect = self.windows[i].rect;
            if !rect.contains(x, y) {
                continue;
            }
            if y < rect.y + TITLE_H {
                let centers = traffic_centers(rect);
                for (k, c) in centers.iter().enumerate() {
                    let dx = x - c.0;
                    let dy = y - c.1;
                    if dy.abs() <= 14 && dx * dx + dy * dy <= 14 * 14 {
                        return 700 + i as u64 * 10 + k as u64;
                    }
                }
                return 750 + i as u64;
            }
            if matches!(self.windows[i].state, AppState::Wine(_)) {
                // У окна Wine нет нашей подсветки: движение мыши уходит в XTest,
                // а сцену перерисовываем только при обновлении кадра Xvfb.
                return 950 + i as u64;
            }
            // Внутри тела окна приложения сами подсвечивают элементы под курсором —
            // считаем любое смещение изменением сцены.
            return 1000 + ((i as u64) << 40) + ((x as u64) << 20) + (y as u64);
        }
        799
    }

    /// Перемещает курсор и сообщает, нужно ли перерисовать сцену целиком.
    fn cursor_moved_to(&mut self, nx: i32, ny: i32) -> bool {
        let before = self.hover_sig(self.cursor_x, self.cursor_y);
        self.set_cursor(nx, ny);
        self.wine_motion_forward();
        let after = self.hover_sig(self.cursor_x, self.cursor_y);
        if self.drag.is_some() || before != after {
            true
        } else {
            self.cursor_pending = true;
            false
        }
    }

    // ---------- ввод ----------
    pub fn handle_event(&mut self, ev: &InputEvent) -> bool {
        match ev {
            InputEvent::MouseMove { dx, dy } => {
                let nx = self.cursor_x + dx;
                let ny = self.cursor_y + dy;
                self.cursor_moved_to(nx, ny)
            }
            InputEvent::MouseMoveAbs { x, y } => {
                // vmmouse (VMware) отдаёт координаты 0..65535 — масштабируем в пиксели.
                let px = (*x * (self.w - 1)) / 65535;
                let py = (*y * (self.h - 1)) / 65535;
                self.cursor_moved_to(px, py)
            }
            InputEvent::MouseButton { code, value } => {
                if self.wine_button(*code, *value) {
                    if *code == lumen_ui::input::BTN_LEFT {
                        self.mouse_down = *value == 1;
                        if *value == 0 {
                            self.drag = None;
                        }
                    }
                    return true;
                }
                if *code == lumen_ui::input::BTN_LEFT {
                    if *value == 1 {
                        self.mouse_down = true;
                        self.mouse_down_at(self.cursor_x, self.cursor_y);
                    } else if *value == 0 {
                        self.mouse_down = false;
                        self.drag = None;
                    }
                    true
                } else if *code == lumen_ui::input::BTN_RIGHT {
                    if *value == 1 {
                        self.desktop_right_click(self.cursor_x, self.cursor_y);
                    }
                    true
                } else {
                    false
                }
            }
            InputEvent::Wheel { delta } => {
                if !self.wine_wheel(*delta) {
                    self.wheel_at(self.cursor_x, self.cursor_y, *delta);
                }
                true
            }
            InputEvent::Key { code, value } => self.handle_key(*code, *value),
            InputEvent::RightClick => {
                // Правый клик по рабочему столу: контекстное меню ярлыков
                self.desktop_right_click(self.cursor_x, self.cursor_y);
                true
            }
        }
    }

    fn handle_key(&mut self, code: u16, value: i32) -> bool {
        if self.wine_key(code, value) {
            match code {
                KEY_LEFTSHIFT | KEY_RIGHTSHIFT => self.shift = value != 0,
                KEY_LEFTCTRL | KEY_RIGHTCTRL => self.ctrl = value != 0,
                KEY_LEFTALT | KEY_RIGHTALT => self.alt = value != 0,
                _ => {}
            }
            return false;
        }
        match code {
            KEY_LEFTSHIFT | KEY_RIGHTSHIFT => {
                self.shift = value != 0;
                return false;
            }
            KEY_LEFTCTRL | KEY_RIGHTCTRL => {
                self.ctrl = value != 0;
                return false;
            }
            KEY_LEFTALT | KEY_RIGHTALT => {
                self.alt = value != 0;
                return false;
            }
            KEY_CAPSLOCK => {
                if value == 1 {
                    self.caps = !self.caps;
                }
                return false;
            }
            _ => {}
        }
        if value == 0 {
            return false;
        }
        let ch = map_char(code, self.shift, self.caps, self.ru);
        let ev = KeyEvent {
            code,
            ch,
            shift: self.shift,
            ctrl: self.ctrl,
            alt: self.alt,
        };
        let mut open_text: Option<String> = None;
        let mut loef_req: Option<String> = None;
        let mut wine_req: Option<String> = None;
        let mut wallpaper_req: Option<usize> = None;
        let mut reboot_req = false;
        let top_idx = self.windows.iter().rposition(|w| !w.minimized);
        if let Some(win) = top_idx.map(|i| &mut self.windows[i]) {
            let body = Self::body_rect(win.rect);
            match &mut win.state {
                AppState::Files(a) => match a.on_key(&ev, body) {
                    FilesAction::OpenText(p) => open_text = Some(p),
                    FilesAction::OpenLoef(p) => loef_req = Some(p),
                    _ => {}
                },
                AppState::Notepad(a) => a.on_key(&ev, body, &self.fonts),
                AppState::Minecraft(a) => a.on_key(&ev, body, &self.fonts),
                AppState::Browser(a) => a.on_key(&ev, body),
                AppState::Steam(a) => {
                    a.on_key(&ev, body);
                    if let Some(p) = a.wine_request.take() {
                        wine_req = Some(p);
                    }
                }
                AppState::Tasks(a) => a.on_key(&ev, body),
                AppState::Graphics(a) => a.on_key(&ev, body),
                AppState::Compat(a) => {
                    a.on_key(&ev, body);
                    if let Some(p) = a.wine_request.take() {
                        wine_req = Some(p);
                    }
                }
                AppState::Settings(a) => {
                    a.on_key(&ev, body, &self.fonts);
                    if let Some(idx) = a.wallpaper_request.take() {
                        wallpaper_req = Some(idx);
                    }
                }
                AppState::Updates(a) => {
                    a.on_key(&ev, body, &self.fonts);
                    if a.reboot_request {
                        a.reboot_request = false;
                        reboot_req = true;
                    }
                }
                AppState::Installer(a) => {
                    a.on_key(&ev, body);
                    if a.reboot_request {
                        a.reboot_request = false;
                        reboot_req = true;
                    }
                }
                AppState::Wine(w) => w.key(code, value),
            }
            if code == 1 && value == 1 {
                // Esc закрывает оверлеи
                self.launchpad = false;
                self.control_menu = false;
                self.power_menu = false;
                self.shortcut_chooser = false;
                self.ctx_menu = None;
            }
        }
        if let Some(p) = open_text {
            self.open_notepad_with(&p);
        }
        if let Some(p) = loef_req {
            self.loef_pending = Some(p);
        }
        if let Some(p) = wine_req {
            self.open_wine_with(&p);
        }
        if let Some(idx) = wallpaper_req {
            self.set_wallpaper(idx);
        }
        if reboot_req {
            self.power_action(false);
        }
        true
    }

    fn top_visible_window_at(&self, x: i32, y: i32) -> Option<usize> {
        for i in (0..self.windows.len()).rev() {
            if self.windows[i].minimized {
                continue;
            }
            if self.windows[i].rect.contains(x, y) {
                return Some(i);
            }
        }
        None
    }

    fn wine_motion_forward(&mut self) {
        let (cx, cy) = (self.cursor_x, self.cursor_y);
        if let Some(i) = self.top_visible_window_at(cx, cy) {
            let body = Self::body_rect(self.windows[i].rect);
            if !body.contains(cx, cy) {
                return;
            }
            if let AppState::Wine(w) = &mut self.windows[i].state {
                if let Some(xy) = w.x11_point(cx, cy) {
                    w.motion(xy.0, xy.1);
                }
            }
        }
    }

    fn wine_button(&mut self, code: u16, value: i32) -> bool {
        if value != 0 && value != 1 {
            return false;
        }
        let (cx, cy) = (self.cursor_x, self.cursor_y);
        let idx = match self.top_visible_window_at(cx, cy) {
            Some(i) => i,
            None => return false,
        };
        let body = Self::body_rect(self.windows[idx].rect);
        if !body.contains(cx, cy) {
            return false;
        }
        let btn = match code {
            lumen_ui::input::BTN_LEFT => 1u32,
            lumen_ui::input::BTN_MIDDLE => 2u32,
            lumen_ui::input::BTN_RIGHT => 3u32,
            _ => return false,
        };
        if let AppState::Wine(w) = &mut self.windows[idx].state {
            if let Some(xy) = w.x11_point(cx, cy) {
                if value == 1 {
                    w.motion(xy.0, xy.1);
                }
                w.button(btn, value == 1);
                return true;
            }
        }
        false
    }

    fn wine_wheel(&mut self, delta: i32) -> bool {
        let (cx, cy) = (self.cursor_x, self.cursor_y);
        let idx = match self.top_visible_window_at(cx, cy) {
            Some(i) => i,
            None => return false,
        };
        let body = Self::body_rect(self.windows[idx].rect);
        if !body.contains(cx, cy) {
            return false;
        }
        if let AppState::Wine(w) = &mut self.windows[idx].state {
            if let Some(xy) = w.x11_point(cx, cy) {
                w.wheel(delta, xy);
                return true;
            }
        }
        false
    }

    fn wine_key(&mut self, code: u16, value: i32) -> bool {
        let top = self.windows.iter().rposition(|w| !w.minimized);
        if let Some(i) = top {
            if let AppState::Wine(w) = &mut self.windows[i].state {
                w.key(code, value);
                return true;
            }
        }
        false
    }

    fn power_action(&mut self, poweroff: bool) {
        self.power_menu = false;
        unsafe {
            libc::sync();
            if poweroff {
                libc::reboot(libc::RB_POWER_OFF);
            } else {
                libc::reboot(libc::RB_AUTOBOOT);
            }
        }
    }

    fn mouse_down_at(&mut self, x: i32, y: i32) {
        // модальный диалог «Создать ярлык приложения»
        if self.shortcut_chooser {
            let apps = Self::chooser_apps();
            for (i, id) in apps.iter().enumerate() {
                if self.chooser_cell(i).contains(x, y) {
                    self.shortcut_chooser = false;
                    self.create_app_shortcut(*id);
                    return;
                }
            }
            if !self.chooser_rect().contains(x, y) {
                self.shortcut_chooser = false;
            }
            return;
        }
        // контекстное меню рабочего стола (правый клик)
        if let Some((_, _, target)) = self.ctx_menu {
            for (r, label) in self.ctx_items() {
                if r.contains(x, y) {
                    self.ctx_menu = None;
                    match label {
                        "Открыть" => {
                            if let Some(i) = target {
                                self.open_shortcut(i);
                            }
                        }
                        "Удалить ярлык" => {
                            if let Some(i) = target {
                                self.delete_shortcut(i);
                            }
                        }
                        _ => self.shortcut_chooser = true,
                    }
                    return;
                }
            }
            self.ctx_menu = None;
        }
        // 0) Launchpad открыт — только он и верхняя панель
        if self.launchpad {
            if y < TOPBAR_H {
                self.launchpad = false;
            } else if let Some(id) = self.launchpad_index_at(x, y) {
                self.launchpad = false;
                self.open_app(id);
                return;
            } else if self.launchpad_header().contains(x, y) {
                self.launchpad = false;
                return;
            } else {
                self.launchpad = false;
                return;
            }
        }
        // 1) 🍎-меню (панель управления)
        if self.control_menu {
            for (r, label) in self.control_items() {
                if r.contains(x, y) {
                    self.control_menu = false;
                    match label {
                        "О системе" => self.open_app(AppId::Tasks),
                        "Настройки" => self.open_app(AppId::Settings),
                        "Обновления" => self.open_app(AppId::Updates),
                        "Совместимость" => self.open_app(AppId::Compat),
                        "Launchpad" => self.launchpad = true,
                        "Создать ярлык" => self.shortcut_chooser = true,
                        "Перезагрузить" => self.power_action(false),
                        _ => self.power_action(true),
                    }
                    return;
                }
            }
            if !self.control_menu_rect().contains(x, y) {
                self.control_menu = false;
            }
        }
        // 2) меню питания
        if self.power_menu {
            let (r_reboot, r_power) = self.power_menu_rects();
            if r_reboot.contains(x, y) {
                self.power_action(false);
                return;
            }
            if r_power.contains(x, y) {
                self.power_action(true);
                return;
            }
            if !self.power_menu_rect().contains(x, y) {
                self.power_menu = false;
            }
        }
        // 3) верхняя панель
        if y < TOPBAR_H {
            if self.menu_btn_rect().contains(x, y) {
                self.control_menu = !self.control_menu;
                self.power_menu = false;
                return;
            }
            if self.app_menu_btn().contains(x, y) {
                self.open_app(AppId::Files);
                return;
            }
            if self.layout_pill_rect().contains(x, y) {
                self.ru = !self.ru;
                return;
            }
            if self.power_btn_rect().contains(x, y) {
                self.power_menu = !self.power_menu;
                self.control_menu = false;
                return;
            }
            return;
        }
        // 4) док
        if let Some(i) = self.dock_index_at(x, y) {
            match DOCK_ORDER[i] {
                Some(id) => self.open_app(id),
                None => self.launchpad = true,
            }
            return;
        }
        // 5) ярлыки рабочего стола (под окнами)
        if self.top_visible_window_at(x, y).is_none() {
            if let Some(i) = self.shortcut_at(x, y) {
                let now = Instant::now();
                let double = self
                    .last_click
                    .map(|(t, lx, ly)| {
                        now.duration_since(t) < Duration::from_millis(700)
                            && (lx - x).abs() <= 6
                            && (ly - y).abs() <= 6
                    })
                    .unwrap_or(false);
                self.last_click = Some((now, x, y));
                self.shortcut_sel = Some(i);
                if double {
                    self.open_shortcut(i);
                }
                return;
            }
            self.shortcut_sel = None;
        }
        // 6) окна (сверху вниз)
        let n = self.windows.len();
        for i in (0..n).rev() {
            if self.windows[i].minimized {
                continue;
            }
            let rect = self.windows[i].rect;
            if !rect.contains(x, y) {
                continue;
            }
            let id = self.windows[i].id;
            let centers = traffic_centers(rect);
            let mut hit_light: Option<usize> = None;
            for (k, c) in centers.iter().enumerate() {
                let dx = x - c.0;
                let dy = y - c.1;
                if dy.abs() <= 14 && dx * dx + dy * dy <= 14 * 14 {
                    hit_light = Some(k);
                    break;
                }
            }
            if let Some(k) = hit_light {
                match k {
                    0 => {
                        self.windows.remove(i);
                    }
                    1 => {
                        // сворачивание с анимацией в док; по завершении окно уйдёт в начало списка
                        self.minimize_window(i);
                    }
                    _ => {
                        let work = Rect::new(8, TOPBAR_H + 6, self.w - 16, self.h - TOPBAR_H - 6 - DOCK_H - 18);
                        let target = if let Some(saved) = self.windows[i].saved.take() {
                            saved
                        } else {
                            self.windows[i].saved = Some(rect);
                            work
                        };
                        self.zoom_window(i, target);
                    }
                }
                return;
            }
            let last_active = self.windows.iter().rposition(|w| !w.minimized);
            let is_top = last_active == Some(i);
            let new_idx = if !is_top { self.focus_app(id) } else { i };
            let rect2 = self.windows[new_idx].rect;
            if y < rect2.y + TITLE_H {
                self.drag = Some(Drag {
                    id,
                    off_x: x - rect2.x,
                    off_y: y - rect2.y,
                });
                return;
            }
            let body = Self::body_rect(rect2);
            let now = Instant::now();
            let double = self
                .last_click
                .map(|(t, lx, ly)| {
                    now.duration_since(t) < Duration::from_millis(700)
                        && (lx - x).abs() <= 6
                        && (ly - y).abs() <= 6
                })
                .unwrap_or(false);
            self.last_click = Some((now, x, y));
            let mut action: Option<FilesAction> = None;
            let mut wine_req: Option<String> = None;
            let mut wallpaper_req: Option<usize> = None;
            let mut reboot_click = false;
            match &mut self.windows[new_idx].state {
                AppState::Files(a) => {
                    let act = a.on_click(x, y, body, double);
                    if !matches!(act, FilesAction::None) {
                        action = Some(act);
                    }
                }
                AppState::Notepad(a) => a.on_click(x, y, body, &self.fonts),
                AppState::Minecraft(a) => a.on_click(x, y, body, &self.fonts),
                AppState::Browser(a) => a.on_click(x, y, body, &self.fonts),
                AppState::Steam(a) => {
                    a.on_click(x, y, body, &self.fonts);
                    if let Some(p) = a.wine_request.take() {
                        wine_req = Some(p);
                    }
                }
                AppState::Tasks(a) => a.on_click(x, y, body, double),
                AppState::Graphics(a) => a.on_click(x, y, body, &self.fonts),
                AppState::Compat(a) => {
                    a.on_click(x, y, body);
                    if let Some(p) = a.wine_request.take() {
                        wine_req = Some(p);
                    }
                }
                AppState::Settings(a) => {
                    a.on_click(x, y, body, &self.fonts);
                    if let Some(idx) = a.wallpaper_request.take() {
                        wallpaper_req = Some(idx);
                    }
                }
                AppState::Updates(a) => {
                    a.on_click(x, y, body, &self.fonts);
                    if a.reboot_request {
                        a.reboot_request = false;
                        reboot_click = true;
                    }
                }
                AppState::Installer(a) => {
                    a.on_click(x, y, body, &self.fonts);
                    if a.reboot_request {
                        a.reboot_request = false;
                        reboot_click = true;
                    }
                }
                AppState::Wine(_) => {}
            }
            if let Some(act) = action {
                match act {
                    FilesAction::OpenText(p) => self.open_notepad_with(&p),
                    FilesAction::OpenHtml(p) => self.open_browser_with(&p),
                    FilesAction::InstallDeb(p) => self.install_deb_with(&p),
                    FilesAction::InspectExe(p) => self.inspect_exe_with(&p),
                    FilesAction::OpenLoef(p) => {
                        crate::klog(&format!("loef: выбран файл {}", p));
                        self.loef_pending = Some(p);
                    }
                    FilesAction::None => {}
                }
            }
            if let Some(p) = wine_req {
                self.open_wine_with(&p);
            }
            if let Some(idx) = wallpaper_req {
                self.set_wallpaper(idx);
            }
            if reboot_click {
                self.power_action(false);
            }
            return;
        }
    }

    fn wheel_at(&mut self, x: i32, y: i32, delta: i32) {
        let n = self.windows.len();
        for i in (0..n).rev() {
            if self.windows[i].minimized {
                continue;
            }
            let rect = self.windows[i].rect;
            if !rect.contains(x, y) {
                continue;
            }
            let body = Self::body_rect(rect);
            match &mut self.windows[i].state {
                AppState::Files(a) => a.on_wheel(delta, body),
                AppState::Notepad(a) => a.on_wheel(delta, body, &self.fonts),
                AppState::Minecraft(_) => {}
                AppState::Browser(a) => a.on_wheel(delta, body),
                AppState::Steam(a) => a.on_wheel(delta, body),
                AppState::Tasks(a) => a.on_wheel(delta, body),
                AppState::Graphics(_) => {}
                AppState::Compat(a) => a.on_wheel(delta, body),
                AppState::Settings(_) => {}
                AppState::Updates(_) => {}
                AppState::Installer(_) => {}
                AppState::Wine(_) => {}
            }
            return;
        }
    }

    /// Проверяет фоновые процессы приложений; true — нужна перерисовка.
    pub fn poll_apps(&mut self) -> bool {
        let mut dirty = false;
        // Ярлыки на рабочем столе могли создать/удалить из «Файлов» или извне.
        let m = shortcuts_dir_mtime();
        if m != self.shortcuts_mtime {
            self.shortcuts_mtime = m;
            self.shortcuts = load_shortcuts();
            if let Some(i) = self.shortcut_sel {
                if i >= self.shortcuts.len() {
                    self.shortcut_sel = None;
                }
            }
            dirty = true;
        }
        let mut wallpaper_req: Option<usize> = None;
        let mut wine_req: Option<String> = None;
        let mut reboot_req = false;
        for win in self.windows.iter_mut() {
            match &mut win.state {
                AppState::Files(f) => {
                    if f.poll() {
                        dirty = true;
                    }
                }
                AppState::Minecraft(m) => {
                    if m.poll() {
                        dirty = true;
                    }
                }
                AppState::Tasks(t) => {
                    if t.poll() {
                        dirty = true;
                    }
                }
                AppState::Graphics(g) => {
                    if g.poll() {
                        dirty = true;
                    }
                }
                AppState::Compat(c) => {
                    if c.poll() {
                        dirty = true;
                    }
                }
                AppState::Settings(s) => {
                    if s.poll() {
                        dirty = true;
                    }
                    if let Some(idx) = s.wallpaper_request.take() {
                        wallpaper_req = Some(idx);
                    }
                }
                AppState::Wine(w) => {
                    if w.poll() {
                        dirty = true;
                    }
                }
                AppState::Browser(b) => {
                    if b.poll() {
                        dirty = true;
                    }
                }
                AppState::Steam(s) => {
                    if s.poll() {
                        dirty = true;
                    }
                    // Автозапуск установщика Steam после загрузки или кнопка «Открыть Steam».
                    if let Some(p) = s.wine_request.take() {
                        wine_req = Some(p);
                    }
                }
                AppState::Updates(u) => {
                    if u.poll() {
                        dirty = true;
                    }
                    if u.reboot_request {
                        u.reboot_request = false;
                        reboot_req = true;
                    }
                }
                AppState::Installer(i) => {
                    if i.poll() {
                        dirty = true;
                    }
                    if i.reboot_request {
                        i.reboot_request = false;
                        reboot_req = true;
                    }
                }
                _ => {}
            }
        }
        if let Some(idx) = wallpaper_req {
            self.set_wallpaper(idx);
            dirty = true;
        }
        if let Some(p) = wine_req {
            self.open_wine_with(&p);
            dirty = true;
        }
        if reboot_req {
            self.power_action(false);
        }
        dirty
    }

    pub fn needs_blink(&self) -> bool {
        self.windows.iter().any(|w| {
            matches!(
                w.state,
                AppState::Notepad(_)
                    | AppState::Minecraft(_)
                    | AppState::Browser(_)
                    | AppState::Settings(_)
                    | AppState::Updates(_)
            )
        })
    }

    // ---------- отрисовка ----------
    pub fn draw(&mut self) {
        // обои (готовый кэш: градиент и свечение считаются один раз)
        self.canvas.px.copy_from_slice(&self.bg_cache);

        if !self.launchpad {
            self.draw_shortcuts();
            if self.windows.iter().any(|w| !w.minimized) {
                self.draw_windows();
            }
        }
        if self.launchpad {
            // затемняем обои под Launchpad
            self.canvas.fill_rect_a(0, TOPBAR_H, self.w, self.h - TOPBAR_H, 0x060A14, 0.80);
        }
        self.draw_topbar();
        self.draw_dock();
        if self.launchpad {
            self.draw_launchpad();
        }
        if self.control_menu {
            self.draw_control_menu();
        }
        if self.power_menu {
            self.draw_power_menu();
        }
        if self.ctx_menu.is_some() {
            self.draw_ctx_menu();
        }
        if self.shortcut_chooser {
            self.draw_shortcut_chooser();
        }
        self.draw_error_notice();
        // Копируем сцену без курсора в кэш, затем рисуем курсор поверх.
        self.scene.copy_from_slice(&self.canvas.px);
        let cx = self.cursor_dx.round() as i32;
        let cy = self.cursor_dy.round() as i32;
        icons::caret(&mut self.canvas, cx, cy, 0xF4F7FF);
        self.cursor_drawn = Some((cx, cy));
        self.cursor_pending = false;
    }

    /// Заметное сообщение об ошибке (например, не удалось запустить .LOEF).
    fn draw_error_notice(&mut self) {
        let Some((text, _)) = self.error_notice.clone() else {
            return;
        };
        let max_w = 720.min(self.w - 120).max(200);
        let mut lines: Vec<String> = Vec::new();
        for para in text.lines() {
            let mut line = String::new();
            for word in para.split_whitespace() {
                let cand = if line.is_empty() {
                    word.to_string()
                } else {
                    format!("{} {}", line, word)
                };
                if self.fonts.f15.text_width(&cand) <= max_w || line.is_empty() {
                    line = cand;
                } else {
                    lines.push(std::mem::take(&mut line));
                    line = word.to_string();
                }
            }
            lines.push(line);
        }
        if lines.len() > 10 {
            lines.truncate(10);
            lines.push("…".to_string());
        }
        let lh = self.fonts.f15.line_height;
        let title_h = self.fonts.f17b.line_height;
        let w = max_w + 48;
        let h = 18 + title_h + 10 + lines.len() as i32 * lh + 18;
        let r = Rect::new((self.w - w) / 2, TOPBAR_H + 26, w, h);
        self.canvas
            .round_rect_a(Rect::new(r.x, r.y + 6, r.w, r.h), 18.0, 0x000000, 0.45);
        self.canvas.round_rect_a(r, 16.0, 0x2A1418, 0.97);
        self.canvas.round_rect_stroke(r, 16.0, 0xF05A52, 1.5);
        self.fonts.f17b.draw(
            &mut self.canvas,
            r.x + 24,
            r.y + 16,
            "Ошибка запуска программы",
            0xFF9AA2,
        );
        let ty = r.y + 18 + title_h + 10;
        for (i, l) in lines.iter().enumerate() {
            self.fonts.f15.draw_clip(
                &mut self.canvas,
                r.x + 24,
                ty + i as i32 * lh,
                l,
                0xF4E6E8,
                Some(r),
            );
        }
    }

    /// Прямоугольник, в котором сейчас нарисован курсор (с запасом под тень).
    pub fn cursor_cell(&self) -> Option<Rect> {
        self.cursor_drawn.map(|(x, y)| Rect::new(x - 4, y - 4, 30, 32))
    }

    /// Быстрое обновление только курсора: старый курсор стирается восстановлением
    /// пикселей из кэша сцены, новый рисуется поверх. Сцена не перерисовывается.
    pub fn redraw_cursor_only(&mut self) {
        if let Some((ox, oy)) = self.cursor_drawn {
            let x0 = (ox - 4).max(0);
            let y0 = (oy - 4).max(0);
            let x1 = (ox + 26).min(self.w);
            let y1 = (oy + 28).min(self.h);
            if x0 < x1 && y0 < y1 {
                for yy in y0..y1 {
                    let row = (yy * self.w) as usize;
                    let a = row + x0 as usize;
                    let b = row + x1 as usize;
                    self.canvas.px[a..b].copy_from_slice(&self.scene[a..b]);
                }
            }
        }
        let cx = self.cursor_dx.round() as i32;
        let cy = self.cursor_dy.round() as i32;
        icons::caret(&mut self.canvas, cx, cy, 0xF4F7FF);
        self.cursor_drawn = Some((cx, cy));
        self.cursor_pending = false;
    }

    // ---------- ярлыки рабочего стола ----------

    fn shortcut_cell(&self, i: usize) -> Rect {
        let cols = ((self.w - 28) / SC_CELL_W).max(1);
        let col = i as i32 % cols;
        let row = i as i32 / cols;
        Rect::new(14 + col * SC_CELL_W, TOPBAR_H + 14 + row * SC_CELL_H, SC_CELL_W, SC_CELL_H)
    }

    fn shortcut_at(&self, x: i32, y: i32) -> Option<usize> {
        for i in 0..self.shortcuts.len() {
            if self.shortcut_cell(i).contains(x, y) {
                return Some(i);
            }
        }
        None
    }

    fn reload_shortcuts(&mut self) {
        self.shortcuts = load_shortcuts();
        self.shortcuts_mtime = shortcuts_dir_mtime();
        if let Some(i) = self.shortcut_sel {
            if i >= self.shortcuts.len() {
                self.shortcut_sel = None;
            }
        }
    }

    fn create_app_shortcut(&mut self, id: AppId) {
        let name = app_name(id);
        let target = format!("app:{}", app_key(id));
        match create_shortcut_file(name, &target) {
            Ok(path) => crate::klog(&format!("shortcuts: создан ярлык {}", path)),
            Err(e) => crate::klog(&format!("shortcuts: ошибка: {}", e)),
        }
        self.reload_shortcuts();
    }

    fn delete_shortcut(&mut self, idx: usize) {
        let Some(sc) = self.shortcuts.get(idx) else { return };
        let file = sc.file.clone();
        match std::fs::remove_file(&file) {
            Ok(()) => crate::klog(&format!("shortcuts: удалён ярлык {}", file)),
            Err(e) => crate::klog(&format!("shortcuts: не удалось удалить {}: {}", file, e)),
        }
        self.shortcut_sel = None;
        self.reload_shortcuts();
    }

    fn open_files_at(&mut self, path: &str) {
        if self.win_index(AppId::Files).is_none() {
            self.open_app(AppId::Files);
        } else {
            self.focus_app(AppId::Files);
        }
        if let Some(i) = self.win_index(AppId::Files) {
            if let AppState::Files(f) = &mut self.windows[i].state {
                f.navigate(path);
            }
        }
    }

    fn open_shortcut_path(&mut self, path: &str) {
        let p = std::path::Path::new(path);
        if p.is_dir() {
            self.open_files_at(path);
            return;
        }
        let ext = p
            .extension()
            .map(|e| e.to_string_lossy().to_lowercase())
            .unwrap_or_default();
        match ext.as_str() {
            "html" | "htm" => self.open_browser_with(path),
            "deb" => self.install_deb_with(path),
            "exe" => self.open_wine_with(path),
            "loef" => {
                crate::klog(&format!("loef: выбран файл {}", path));
                self.loef_pending = Some(path.to_string());
            }
            _ => self.open_notepad_with(path),
        }
    }

    fn open_shortcut(&mut self, idx: usize) {
        let Some(sc) = self.shortcuts.get(idx).cloned() else { return };
        if let Some(id) = sc.app {
            self.open_app(id);
        } else if !sc.path.is_empty() {
            self.open_shortcut_path(&sc.path);
        }
        let _ = sc.target;
    }

    fn desktop_right_click(&mut self, x: i32, y: i32) {
        if self.launchpad || self.shortcut_chooser || y < TOPBAR_H {
            return;
        }
        if self.control_menu || self.power_menu {
            self.control_menu = false;
            self.power_menu = false;
            return;
        }
        if self.dock_index_at(x, y).is_some() {
            return;
        }
        if self.top_visible_window_at(x, y).is_some() {
            return;
        }
        let target = self.shortcut_at(x, y);
        self.shortcut_sel = target;
        self.ctx_menu = Some((x, y, target));
    }

    fn ctx_menu_geom(&self) -> Option<(Rect, Vec<(Rect, &'static str)>)> {
        let (mx, my, target) = self.ctx_menu?;
        let labels: Vec<&'static str> = if target.is_some() {
            vec!["Открыть", "Удалить ярлык"]
        } else {
            vec!["Создать ярлык приложения…"]
        };
        let w = 224;
        let hh = 8 + labels.len() as i32 * 32 + 4;
        let x = mx.min(self.w - w - 10).max(10);
        let y = my.min(self.h - hh - 10).max(TOPBAR_H + 4);
        let items: Vec<(Rect, &'static str)> = labels
            .iter()
            .enumerate()
            .map(|(i, l)| (Rect::new(x + 4, y + 4 + i as i32 * 32, w - 8, 30), *l))
            .collect();
        Some((Rect::new(x, y, w, hh), items))
    }

    fn ctx_items(&self) -> Vec<(Rect, &'static str)> {
        self.ctx_menu_geom().map(|(_, it)| it).unwrap_or_default()
    }

    fn draw_ctx_menu(&mut self) {
        let Some((m, items)) = self.ctx_menu_geom() else { return };
        self.canvas.round_rect_a(Rect::new(m.x, m.y + 4, m.w, m.h), 14.0, 0x000000, 0.35);
        self.canvas.round_rect_a(m, 12.0, SURFACE_2, 0.97);
        self.canvas.round_rect_stroke(m, 12.0, BORDER, 1.0);
        let mouse = (self.cursor_x, self.cursor_y);
        for (r, label) in items {
            let hov = r.contains(mouse.0, mouse.1);
            if hov {
                self.canvas.round_rect(r, 8.0, SURFACE_3);
            }
            let col = if label == "Удалить ярлык" {
                if hov { DANGER } else { TEXT_DIM }
            } else if hov {
                TEXT
            } else {
                TEXT_DIM
            };
            let ty = r.y + (r.h - self.fonts.f15.line_height) / 2;
            self.fonts.f15.draw(&mut self.canvas, r.x + 10, ty, label, col);
        }
    }

    fn chooser_apps() -> Vec<AppId> {
        vec![
            AppId::Files,
            AppId::Notepad,
            AppId::Minecraft,
            AppId::Browser,
            AppId::Steam,
            AppId::Tasks,
            AppId::Graphics,
            AppId::Compat,
            AppId::Settings,
            AppId::Updates,
            AppId::Installer,
        ]
    }

    fn chooser_rect(&self) -> Rect {
        let w = 640.min(self.w - 80);
        let h = 420.min(self.h - 120);
        Rect::new((self.w - w) / 2, (self.h - h) / 2, w, h)
    }

    fn chooser_cell(&self, i: usize) -> Rect {
        let r = self.chooser_rect();
        let cols = 4;
        let cw = (r.w - 32) / cols;
        let ch = 104;
        Rect::new(r.x + 16 + (i as i32 % cols) * cw, r.y + 72 + (i as i32 / cols) * ch, cw, ch)
    }

    fn draw_shortcut_chooser(&mut self) {
        self.canvas.fill_rect_a(0, 0, self.w, self.h, 0x060A14, 0.72);
        let r = self.chooser_rect();
        self.canvas.round_rect_a(Rect::new(r.x, r.y + 6, r.w, r.h), 20.0, 0x000000, 0.35);
        self.canvas.round_rect_a(r, 18.0, SURFACE_2, 0.98);
        self.canvas.round_rect_stroke(r, 18.0, BORDER, 1.0);
        let title = "Создать ярлык приложения";
        let tw = self.fonts.f22b.text_width(title);
        self.fonts.f22b.draw(&mut self.canvas, r.x + (r.w - tw) / 2, r.y + 16, title, TEXT);
        let hint = "Выберите приложение — ярлык появится на рабочем столе (Esc — отмена)";
        let hw = self.fonts.f13.text_width(hint);
        self.fonts.f13.draw(&mut self.canvas, r.x + (r.w - hw) / 2, r.y + 46, hint, TEXT_MUTE);
        let mouse = (self.cursor_x, self.cursor_y);
        for (i, id) in Self::chooser_apps().iter().enumerate() {
            let cell = self.chooser_cell(i);
            if cell.bottom() > r.bottom() - 8 {
                break;
            }
            let hov = cell.contains(mouse.0, mouse.1);
            if hov {
                self.canvas.round_rect(cell, 12.0, SURFACE_3);
            }
            let cx = (cell.x + cell.w / 2) as f32;
            let cy = (cell.y + 38) as f32;
            draw_app_icon(&mut self.canvas, *id, cx, cy, 56.0);
            let name = app_name(*id);
            let nw = self.fonts.f15b.text_width(name);
            self.fonts.f15b.draw(
                &mut self.canvas,
                cell.x + (cell.w - nw) / 2,
                cell.y + 78,
                name,
                if hov { TEXT } else { TEXT_DIM },
            );
        }
    }

    fn draw_shortcuts(&mut self) {
        let mouse = (self.cursor_x, self.cursor_y);
        let n = self.shortcuts.len();
        for i in 0..n {
            let sc = self.shortcuts[i].clone();
            let cell = self.shortcut_cell(i);
            if cell.bottom() > self.h - DOCK_H - 12 {
                break;
            }
            let selected = self.shortcut_sel == Some(i);
            let hov = cell.contains(mouse.0, mouse.1);
            if selected || hov {
                self.canvas.round_rect_a(
                    Rect::new(cell.x + 6, cell.y + 2, cell.w - 12, 78),
                    12.0,
                    0xFFFFFF,
                    if selected { 0.22 } else { 0.10 },
                );
            }
            let cx = cell.x as f32 + cell.w as f32 / 2.0;
            let cy = cell.y as f32 + 38.0;
            if sc.is_app {
                if let Some(id) = sc.app {
                    draw_app_icon(&mut self.canvas, id, cx, cy, 46.0);
                }
            } else {
                let p = std::path::Path::new(&sc.path);
                if p.is_dir() {
                    icons::folder(&mut self.canvas, cx, cy, 44.0);
                } else {
                    icons::file_icon(&mut self.canvas, cx, cy, 44.0, 0xBFD0EA);
                }
            }
            // значок ярлыка (стрелка в углу)
            let arrow = Rect::new(cell.x + cell.w / 2 + 12, cell.y + 52, 18, 18);
            self.canvas.round_rect(arrow, 5.0, 0x0E1B2C);
            self.canvas.round_rect_stroke(arrow, 5.0, 0x9DB8E8, 1.0);
            self.canvas.line(arrow.x + 5, arrow.y + 13, arrow.x + 13, arrow.y + 5, 0xE9EEF8);
            self.canvas.line(arrow.x + 8, arrow.y + 5, arrow.x + 13, arrow.y + 5, 0xE9EEF8);
            self.canvas.line(arrow.x + 13, arrow.y + 5, arrow.x + 13, arrow.y + 10, 0xE9EEF8);
            let shown = ui::fit_text(&self.fonts.f13, &sc.name, cell.w - 8);
            let tw = self.fonts.f13.text_width(&shown);
            let tx = cell.x + (cell.w - tw) / 2;
            let ty = cell.y + 84;
            self.fonts.f13.draw(&mut self.canvas, tx + 1, ty + 1, &shown, 0x0A1020);
            self.fonts.f13.draw(&mut self.canvas, tx, ty, &shown, 0xF2F6FF);
        }
    }

    fn draw_launchpad(&mut self) {
        let w = self.w;
        let h = self.h;
        let top = TOPBAR_H;
        let title = "Приложения";
        let tw = self.fonts.f30b.text_width(title);
        self.fonts.f30b.draw(&mut self.canvas, (w - tw) / 2, top + 18, title, TEXT);
        let hint = "Esc или клик вне приложений — закрыть";
        let hw = self.fonts.f13.text_width(hint);
        self.fonts.f13.draw(&mut self.canvas, (w - hw) / 2, top + 58, hint, TEXT_MUTE);
        let mouse = (self.cursor_x, self.cursor_y);
        for (i, slot) in DOCK_ORDER.iter().enumerate() {
            let id = match slot {
                Some(id) => *id,
                None => continue,
            };
            let cell = self.launchpad_cell(i);
            let hov = cell.contains(mouse.0, mouse.1);
            // подложка иконки
            let tile = Rect::new(cell.x + (cell.w - 84) / 2, cell.y + 8, 84, 84);
            if hov {
                self.canvas.round_rect_a(tile, 22.0, SURFACE_2, 0.85);
            }
            let cx = (tile.x + tile.w / 2) as f32;
            let cy = (tile.y + tile.h / 2) as f32;
            draw_app_icon(&mut self.canvas, id, cx, cy, 64.0);
            let name = app_name(id);
            let nw = self.fonts.f15b.text_width(name);
            self.fonts.f15b.draw(&mut self.canvas, cell.x + (cell.w - nw) / 2, cell.y + 98, name, if hov { TEXT } else { TEXT_DIM });
        }
    }

    fn draw_control_menu(&mut self) {
        let m = self.control_menu_rect();
        self.canvas.round_rect_a(Rect::new(m.x, m.y + 4, m.w, m.h), 16.0, 0x000000, 0.40);
        self.canvas.round_rect_a(m, 14.0, SURFACE_2, 0.97);
        self.canvas.round_rect_stroke(m, 14.0, BORDER, 1.0);
        let mouse = (self.cursor_x, self.cursor_y);
        for (r, label) in self.control_items() {
            let hov = r.contains(mouse.0, mouse.1);
            if hov {
                self.canvas.round_rect(r, 8.0, SURFACE_3);
            }
            let y = r.y + (r.h - self.fonts.f15.line_height) / 2;
            let col = if hov { TEXT } else { TEXT_DIM };
            match label {
                "О системе" => {
                    icons::tasks_icon(&mut self.canvas, r.x as f32 + 20.0, r.y as f32 + 15.0, 20.0);
                    self.fonts.f15.draw(&mut self.canvas, r.x + 40, y, "О системе / Диспетчер", col);
                }
                "Настройки" => {
                    icons::settings_icon(&mut self.canvas, r.x as f32 + 20.0, r.y as f32 + 15.0, 20.0);
                    self.fonts.f15.draw(&mut self.canvas, r.x + 40, y, "Настройки", col);
                }
                "Обновления" => {
                    icons::update_icon(&mut self.canvas, r.x as f32 + 20.0, r.y as f32 + 15.0, 20.0);
                    self.fonts.f15.draw(&mut self.canvas, r.x + 40, y, "Обновления", col);
                }
                "Совместимость" => {
                    icons::compat_icon(&mut self.canvas, r.x as f32 + 20.0, r.y as f32 + 15.0, 20.0);
                    self.fonts.f15.draw(&mut self.canvas, r.x + 40, y, "Совместимость", col);
                }
                "Launchpad" => {
                    icons::launchpad_icon(&mut self.canvas, r.x as f32 + 20.0, r.y as f32 + 15.0, 20.0);
                    self.fonts.f15.draw(&mut self.canvas, r.x + 40, y, "Launchpad", col);
                }
                "Создать ярлык" => {
                    icons::tile(&mut self.canvas, r.x as f32 + 20.0, r.y as f32 + 15.0, 15.0, if hov { ACCENT } else { ACCENT_DIM });
                    self.fonts.f15.draw(&mut self.canvas, r.x + 40, y, "Создать ярлык", col);
                }
                "Перезагрузить" => {
                    icons::reload_icon(&mut self.canvas, r.x as f32 + 20.0, r.y as f32 + 15.0, 18.0, col);
                    self.fonts.f15.draw(&mut self.canvas, r.x + 40, y, "Перезагрузить", col);
                }
                _ => {
                    icons::power_icon(&mut self.canvas, r.x as f32 + 20.0, r.y as f32 + 15.0, 7.0, if hov { DANGER } else { TEXT_DIM });
                    self.fonts.f15.draw(&mut self.canvas, r.x + 40, y, "Выключить", if hov { DANGER } else { TEXT_DIM });
                }
            }
        }
    }

    /// Рисует мягкую тень вокруг окна только там, где она видна (рамка вокруг
    /// окна), — тело окна всё равно перекрывает центральную часть.
    fn draw_window_shadow(&mut self, rect: Rect) {
        let layers: [(Rect, f32, f32); 2] = [
            (Rect::new(rect.x - 10, rect.y - 4, rect.w + 20, rect.h + 24), 26.0, 0.20),
            (Rect::new(rect.x - 4, rect.y - 1, rect.w + 8, rect.h + 12), 20.0, 0.28),
        ];
        for (sr, rad, alpha) in layers {
            // верхняя и нижняя полосы (включая скруглённые углы)
            let top_h = rect.y - sr.y;
            if top_h > 0 {
                self.canvas.round_rect_a_clip(sr, rad, 0x000000, alpha, Rect::new(sr.x, sr.y, sr.w, top_h));
            }
            let bot_y = rect.bottom();
            let bot_h = sr.bottom() - bot_y;
            if bot_h > 0 {
                self.canvas.round_rect_a_clip(sr, rad, 0x000000, alpha, Rect::new(sr.x, bot_y, sr.w, bot_h));
            }
            // боковые полосы (без перекрытия с верхней и нижней)
            let left_w = rect.x - sr.x;
            if left_w > 0 {
                self.canvas.round_rect_a_clip(sr, rad, 0x000000, alpha, Rect::new(sr.x, rect.y, left_w, rect.h));
            }
            let right_w = sr.right() - rect.right();
            if right_w > 0 {
                self.canvas.round_rect_a_clip(sr, rad, 0x000000, alpha, Rect::new(rect.right(), rect.y, right_w, rect.h));
            }
        }
    }

    fn draw_windows(&mut self) {
        let n = self.windows.len();
        let mouse = (self.cursor_x, self.cursor_y);
        let blink = self.blink_phase;
        let last_active = self.windows.iter().rposition(|w| !w.minimized);
        for i in 0..n {
            if self.windows[i].minimized {
                continue;
            }
            let rect = self.windows[i].rect;
            let id = self.windows[i].id;
            let active = Some(i) == last_active;
            let title = self.windows[i].title();

            // мягкая многослойная тень как у macOS (только видимая рамка)
            self.draw_window_shadow(rect);
            // тело окна
            self.canvas.round_rect(rect, 14.0, SURFACE);
            self.canvas.round_rect_stroke(
                rect,
                14.0,
                if active { 0x3A4E78 } else { BORDER_SOFT },
                1.0,
            );
            // заголовок: traffic lights слева + имя окна по центру
            self.canvas.round_rect(
                Rect::new(rect.x, rect.y, rect.w, TITLE_H),
                14.0,
                if active { SURFACE_3 } else { SURFACE_2 },
            );
            // выравниваем нижние углы заголовка (рисунок поверх)
            self.canvas
                .fill_rect(rect.x + 1, rect.y + TITLE_H - 14, rect.w - 2, 14, if active { SURFACE_3 } else { SURFACE_2 });
            self.canvas
                .fill_rect(rect.x + 1, rect.y + TITLE_H - 1, rect.w - 2, 1, BORDER_SOFT);

            let centers = traffic_centers(rect);
            let cols = [
                (0xF05A52u32, 0x7A1E1A), // закрыть
                (0xF0C36B, 0x79561A),    // свернуть
                (0x6FE3B0, 0x1F6B4C),    // развернуть
            ];
            for (k, c) in centers.iter().enumerate() {
                let (x, cy) = *c;
                let dist = ((mouse.0 - x) as f32).hypot((mouse.1 - cy) as f32);
                let hot = dist <= 11.0;
                let (col, glyph) = cols[k];
                let base = if active || hot { col } else { 0x56627A };
                self.canvas.circle(x as f32, cy as f32, 6.5, base);
                if hot {
                    if k == 0 {
                        icons::close_icon(&mut self.canvas, x as f32, cy as f32, 7.0, glyph);
                    } else if k == 1 {
                        self.canvas.fill_rect(x - 3, cy - 1, 7, 2, glyph);
                    } else {
                        self.canvas.fill_rect(x - 3, cy - 3, 2, 2, glyph);
                        self.canvas.fill_rect(x + 2, cy - 3, 2, 2, glyph);
                        self.canvas.fill_rect(x - 3, cy + 2, 2, 2, glyph);
                        self.canvas.fill_rect(x + 2, cy + 2, 2, 2, glyph);
                    }
                }
            }
            // заголовок по центру (в узком окне во время анимации не рисуем)
            if rect.w >= 200 {
                let tc = Rect::new(rect.x + 74, rect.y, rect.w - 148, TITLE_H);
                let tshown = ui::fit_text(&self.fonts.f13b, &title, tc.w);
                let tw = self.fonts.f13b.text_width(&tshown);
                self.fonts.f13b.draw_clip(
                    &mut self.canvas,
                    tc.x + (tc.w - tw) / 2,
                    rect.y + (TITLE_H - self.fonts.f13b.line_height) / 2,
                    &tshown,
                    if active { TEXT } else { TEXT_DIM },
                    Some(tc),
                );
            }

            // содержимое
            let body = Rect::new(rect.x + 1, rect.y + TITLE_H, rect.w - 2, rect.h - TITLE_H - 1);
            let m = if body.contains(mouse.0, mouse.1) {
                Some(mouse)
            } else {
                None
            };
            let fonts = &self.fonts;
            // клипаем содержимое по телу окна (скруглённые низ и верх)
            match &mut self.windows[i].state {
                AppState::Files(a) => a.draw(&mut self.canvas, fonts, body, m),
                AppState::Notepad(a) => a.draw(&mut self.canvas, fonts, body, m, blink),
                AppState::Minecraft(a) => a.draw(&mut self.canvas, fonts, body, m),
                AppState::Browser(a) => a.draw(&mut self.canvas, fonts, body, m),
                AppState::Steam(a) => a.draw(&mut self.canvas, fonts, body, m),
                AppState::Tasks(a) => a.draw(&mut self.canvas, fonts, body, m),
                AppState::Graphics(a) => a.draw(&mut self.canvas, fonts, body, m),
                AppState::Compat(a) => a.draw(&mut self.canvas, fonts, body, m, true),
                AppState::Settings(a) => a.draw(&mut self.canvas, fonts, body, m, blink),
                AppState::Updates(a) => a.draw(&mut self.canvas, fonts, body, m, blink),
                AppState::Installer(a) => a.draw(&mut self.canvas, fonts, body, m),
                AppState::Wine(a) => a.draw(&mut self.canvas, fonts, body, m),
            }
            // лёгкая плашка-«шторка» под окном, чтобы скрыть углы содержимого
            let _ = id;
        }
    }

    fn draw_topbar(&mut self) {
        let w = self.w;
        // стеклянная панель (полупрозрачная)
        self.canvas.fill_rect_a(0, 0, w, TOPBAR_H, 0x0A1020, 0.86);
        self.canvas.fill_rect(0, TOPBAR_H - 1, w, 1, 0x2A3A5C);
        let mouse = (self.cursor_x, self.cursor_y);
        // 🍎-логотип (Lumen)
        let mb = self.menu_btn_rect();
        let mh = mb.contains(mouse.0, mouse.1) || self.control_menu;
        if mh {
            self.canvas.round_rect(mb, 7.0, SURFACE_2);
        }
        // логотип Lumen (значок, как у Apple)
        self.canvas.circle(mb.x as f32 + 13.0, mb.y as f32 + 12.0, 6.5, ACCENT);
        self.canvas.circle(mb.x as f32 + 13.0, mb.y as f32 + 12.0, 2.6, 0x0A1020);

        // меню активного приложения
        let app = self
            .windows
            .iter()
            .rev()
            .find(|w| !w.minimized)
            .map(|w| app_name(w.id))
            .unwrap_or("Рабочий стол");
        let ab = self.app_menu_btn();
        let ah = ab.contains(mouse.0, mouse.1);
        if ah {
            self.canvas.round_rect(ab, 7.0, SURFACE_2);
        }
        let ay = (TOPBAR_H - self.fonts.f15b.line_height) / 2;
        self.fonts.f15b.draw(&mut self.canvas, ab.x + 4, ay, app, if ah { TEXT } else { 0xD8E0F0 });
        // пункты меню приложения (декоративные, как в macOS)
        let mut mx = ab.x + 4 + self.fonts.f15b.text_width(app) + 18;
        for item in ["Файл", "Правка", "Вид", "Справка"] {
            let iw = self.fonts.f15.text_width(item);
            if mx + iw < self.w - 320 {
                self.fonts.f15.draw(&mut self.canvas, mx, (TOPBAR_H - self.fonts.f15.line_height) / 2, item, TEXT_DIM);
            }
            mx += iw + 16;
        }

        // раскладка
        let pill = self.layout_pill_rect();
        let hp = pill.contains(mouse.0, mouse.1);
        self.canvas.round_rect(pill, 11.0, if hp { SURFACE_2 } else { 0x16233A });
        let lang = if self.ru { "РУ" } else { "EN" };
        self.fonts.f13b.draw_centered(
            &mut self.canvas,
            pill,
            pill.y + (pill.h - self.fonts.f13b.line_height) / 2,
            lang,
            if self.ru { MINT } else { TEXT_DIM },
        );

        // часы и дата
        let time_w = self.fonts.f15b.text_width(&self.time_text);
        let time_x = pill.x - 14 - time_w;
        self.fonts.f15b.draw(
            &mut self.canvas,
            time_x,
            (TOPBAR_H - self.fonts.f15b.line_height) / 2,
            &self.time_text,
            TEXT,
        );
        let date_w = self.fonts.f13.text_width(&self.date_text);
        let date_x = time_x - 10 - date_w;
        if date_x > self.menu_btn_rect().right() + 200 {
            self.fonts.f13.draw(
                &mut self.canvas,
                date_x,
                (TOPBAR_H - self.fonts.f13.line_height) / 2,
                &self.date_text,
                TEXT_DIM,
            );
        }

        // кнопка питания
        let pb = self.power_btn_rect();
        let hb = pb.contains(mouse.0, mouse.1) || self.power_menu;
        if hb {
            self.canvas.round_rect(pb, 7.0, SURFACE_2);
        }
        icons::power_icon(
            &mut self.canvas,
            pb.x as f32 + 14.0,
            pb.y as f32 + 12.0,
            7.0,
            if hb { TEXT } else { TEXT_DIM },
        );
    }

    fn draw_power_menu(&mut self) {
        let m = self.power_menu_rect();
        self.canvas
            .round_rect_a(Rect::new(m.x, m.y + 4, m.w, m.h), 16.0, 0x000000, 0.35);
        self.canvas.round_rect_a(m, 14.0, SURFACE_2, 0.97);
        self.canvas.round_rect_stroke(m, 14.0, BORDER, 1.0);
        let (r1, r2) = self.power_menu_rects();
        let mouse = (self.cursor_x, self.cursor_y);
        let h1 = r1.contains(mouse.0, mouse.1);
        let h2 = r2.contains(mouse.0, mouse.1);
        if h1 {
            self.canvas.round_rect(r1, 9.0, SURFACE_3);
        }
        if h2 {
            self.canvas.round_rect(r2, 9.0, SURFACE_3);
        }
        self.fonts.f15.draw(
            &mut self.canvas,
            r1.x + 16,
            r1.y + (r1.h - self.fonts.f15.line_height) / 2,
            "Перезагрузить",
            if h1 { TEXT } else { TEXT_DIM },
        );
        self.fonts.f15.draw(
            &mut self.canvas,
            r2.x + 16,
            r2.y + (r2.h - self.fonts.f15.line_height) / 2,
            "Выключить",
            if h2 { DANGER } else { TEXT_DIM },
        );
    }

    fn draw_dock(&mut self) {
        let dock = self.dock_rect();
        // тень + стеклянная подложка
        self.canvas
            .round_rect_a(Rect::new(dock.x, dock.y + 6, dock.w, dock.h), 24.0, 0x000000, 0.40);
        self.canvas.round_rect_a(dock, 24.0, 0x16233A, 0.78);
        self.canvas.round_rect_stroke_a(dock, 24.0, 0x9DB8E8, 1.0, 0.22);
        let mouse = (self.cursor_x, self.cursor_y);
        for i in 0..DOCK_ORDER.len() {
            let r = self.dock_tile_rect(i);
            let raw_hover = r.contains(mouse.0, mouse.1);
            // плавное увеличение при наведении (как в macOS): коэффициент 0..1 зумится
            // экспоненциально, поэтому иконка «надувается» и плавно уменьшается обратно
            let t = self.dock_hover.get(i).copied().unwrap_or(0.0).clamp(0.0, 1.0);
            let cx = (r.x + r.w / 2) as f32;
            let cy = (r.y + r.h / 2) as f32 - 3.0 * t;
            let s = 40.0 * (1.0 + 0.16 * t);
            if t > 0.02 {
                self.canvas.round_rect_a(
                    Rect::new(r.x - 4, r.y - 4 - (3.0 * t) as i32, r.w + 8, r.h + 8),
                    16.0,
                    SURFACE_2,
                    0.75 * t.min(1.0),
                );
            }
            match DOCK_ORDER[i] {
                Some(id) => {
                    draw_app_icon(&mut self.canvas, id, cx, cy, s);
                    if self.win_index(id).is_some() {
                        self.canvas.circle(cx, (dock.bottom() - 6) as f32, 2.6, ACCENT);
                    }
                }
                None => {
                    icons::launchpad_icon(&mut self.canvas, cx, cy, s);
                }
            }
            let _ = raw_hover;
            if i + 1 < DOCK_ORDER.len() && DOCK_ORDER[i + 1].is_none() {
                // разделитель перед Launchpad
                let sx = r.right() + 6;
                self.canvas.fill_rect(sx, dock.y + 14, 1, dock.h - 28, 0x3A4A6B);
            }
        }
    }
}
