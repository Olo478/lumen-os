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
        };
        d.update_clock();
        d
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
    /// Пункты меню-логотипа: О системе, Настройки, Обновления, Совместимость, Launchpad, Перезагрузить, Выключить.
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
            (Rect::new(x, y + 4 + 160, w, h), "Перезагрузить"),
            (Rect::new(x, y + 4 + 192, w, h), "Выключить"),
        ]
    }
    fn control_menu_rect(&self) -> Rect {
        Rect::new(8, TOPBAR_H + 4, 236, 4 + 7 * 32 + 4)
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

    /// Карточка виджета (Little macOS): сетка 4 колонки, клик по виджету открывает приложение.
    fn widget_rect(&self, col: i32, row: i32, colspan: i32, rows: i32) -> Rect {
        let cell = 132;
        let gap = 12;
        let w = cell * colspan + gap * (colspan - 1);
        let h = cell * rows + gap * (rows - 1);
        let x = 26 + col * (cell + gap);
        let y = TOPBAR_H + 26 + row * (cell + gap);
        Rect::new(x, y, w, h)
    }

    fn widget_at(&self, x: i32, y: i32) -> Option<AppId> {
        let zones = [
            (self.widget_rect(0, 0, 3, 1), AppId::Browser),
            (self.widget_rect(0, 1, 2, 1), AppId::Tasks),
            (self.widget_rect(2, 1, 1, 1), AppId::Tasks),
            (self.widget_rect(0, 2, 1, 1), AppId::Tasks),
            (self.widget_rect(1, 2, 1, 1), AppId::Files),
            (self.widget_rect(2, 2, 1, 1), AppId::Notepad),
            (self.widget_rect(0, 3, 1, 1), AppId::Minecraft),
            (self.widget_rect(1, 3, 2, 1), AppId::Browser),
        ];
        for (r, id) in zones {
            if r.contains(x, y) {
                return Some(id);
            }
        }
        None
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
            w.minimized = false;
            if was_min && w.anim.is_none() {
                // восстановление из дока: окно плавно вырастает из точки у дока
                let target = w.rect;
                let from = Rect::new(
                    target.x + target.w / 2 - 50,
                    self.h - DOCK_H - 26,
                    100,
                    56,
                );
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
        self.windows.push(Win { rect, state, id, minimized: false, saved: None, anim: None });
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
        active
    }

    /// Запускает анимацию сворачивания окна в точку дока (жёлтая кнопка).
    fn minimize_window(&mut self, idx: usize) {
        let Some(w) = self.windows.get_mut(idx) else { return };
        if w.anim.is_some() {
            return;
        }
        let from = w.rect;
        let to = Rect::new(
            from.x + from.w / 2 - 50,
            self.h - DOCK_H - 26,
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
        let any_visible = self.windows.iter().any(|w| !w.minimized);
        if !any_visible {
            if let Some(id) = self.widget_at(x, y) {
                return 600 + id as u64;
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
            InputEvent::RightClick => false,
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
        let mut wine_req: Option<String> = None;
        let mut wallpaper_req: Option<usize> = None;
        let mut reboot_req = false;
        let top_idx = self.windows.iter().rposition(|w| !w.minimized);
        if let Some(win) = top_idx.map(|i| &mut self.windows[i]) {
            let body = Self::body_rect(win.rect);
            match &mut win.state {
                AppState::Files(a) => {
                    if let FilesAction::OpenText(p) = a.on_key(&ev, body) {
                        open_text = Some(p);
                    }
                }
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
            }
        }
        if let Some(p) = open_text {
            self.open_notepad_with(&p);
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
        // 5) виджеты (когда нет видимых окон)
        if !self.windows.iter().any(|w| !w.minimized) {
            if let Some(id) = self.widget_at(x, y) {
                self.open_app(id);
            }
            return;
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
        let mut wallpaper_req: Option<usize> = None;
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
            if !self.windows.iter().any(|w| !w.minimized) {
                self.draw_widgets();
            } else {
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
        // Копируем сцену без курсора в кэш, затем рисуем курсор поверх.
        self.scene.copy_from_slice(&self.canvas.px);
        let cx = self.cursor_dx.round() as i32;
        let cy = self.cursor_dy.round() as i32;
        icons::caret(&mut self.canvas, cx, cy, 0xF4F7FF);
        self.cursor_drawn = Some((cx, cy));
        self.cursor_pending = false;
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

    fn draw_widgets(&mut self) {
        let mouse = (self.cursor_x, self.cursor_y);
        let now = clock::now_local();
        let (yy, mm, dd) = clock::ymd_local(now);
        let f = &self.fonts;
        let red = 0xE5484D;

        // --- виджет 1: погода (3×1) ---
        let r = self.widget_rect(0, 0, 3, 1);
        let hov = r.contains(mouse.0, mouse.1);
        self.canvas.round_rect_a(Rect::new(r.x, r.y + 4, r.w, r.h), 24.0, 0x000000, 0.30);
        self.canvas.round_rect_a(r, 24.0, 0x21315C, 0.92);
        self.canvas.glow(r.x as f32 + 30.0, r.y as f32 + 20.0, 110.0, 0x4A7FE8, 0.35);
        self.canvas.round_rect_stroke_a(r, 24.0, if hov { ACCENT } else { 0x44557A }, 1.0, 0.8);
        f.f13b.draw_clip(&mut self.canvas, r.x + 20, r.y + 14, "МОСКВА", TEXT_DIM, Some(r));
        f.f30b.draw_clip(&mut self.canvas, r.x + 20, r.y + 30, "23°", TEXT, Some(r));
        f.f15.draw_clip(&mut self.canvas, r.x + 108, r.y + 42, "Ясно · ночь", TEXT_DIM, Some(r));
        f.f13.draw_clip(&mut self.canvas, r.x + 20, r.y + 86, "ВЛАЖНОСТЬ 68%   ВЕТЕР 6 км/ч   ЗАКАТ 16:42", TEXT_MUTE, Some(r));
        self.canvas.circle(r.x as f32 + r.w as f32 - 58.0, r.y as f32 + 56.0, 26.0, AMBER);
        self.canvas.circle(r.x as f32 + r.w as f32 - 48.0, r.y as f32 + 50.0, 24.0, 0x21315C);

        // --- виджет 2: календарь (2×1) ---
        let r = self.widget_rect(0, 1, 2, 1);
        let hov = r.contains(mouse.0, mouse.1);
        self.canvas.round_rect_a(Rect::new(r.x, r.y + 4, r.w, r.h), 18.0, 0x000000, 0.30);
        self.canvas.round_rect_a(r, 18.0, 0xE9EEF8, 0.96);
        self.canvas.round_rect_stroke_a(r, 18.0, if hov { ACCENT } else { 0xFFFFFF }, 1.0, 0.5);
        let dark = 0x1A2238;
        let head = format!("{} {}", clock::month_name_nom(mm), yy);
        let hw = f.f13b.text_width(&head);
        f.f13b.draw(&mut self.canvas, r.x + (r.w - hw) / 2, r.y + 8, &head, red);
        let col_w = 34;
        let start_x = r.x + (r.w - col_w * 7) / 2;
        for (c, name) in clock::WEEKDAYS_MON.iter().enumerate() {
            let cell = Rect::new(start_x + c as i32 * col_w, r.y + 28, col_w, 16);
            f.f13.draw_centered(&mut self.canvas, cell, r.y + 28, name, 0x8A93A6);
        }
        let wd: usize = clock::weekday_mon0(yy, mm, 1);
        let ndays = clock::days_in_month(yy, mm);
        // сокращаем отступ, чтобы 6 недель влезли в высоту
        let row_h = 15;
        let top_days = r.y + 46;
        for d in 1..=ndays {
            let idx = wd + d as usize - 1;
            let (col, row) = (idx % 7, idx / 7);
            let cx = start_x + col as i32 * col_w + col_w / 2;
            let cy = top_days + row as i32 * row_h;
            let is_today = dd == d;
            if is_today {
                self.canvas.circle(cx as f32, cy as f32 + 7.0, 8.0, red);
            }
            let txt = format!("{}", d);
            let tw = f.f13.text_width(&txt);
            f.f13.draw(&mut self.canvas, cx - tw / 2, cy, &txt, if is_today { 0xFFFFFF } else { dark });
        }

        // --- виджет 3: часы (1×1) ---
        let r = self.widget_rect(2, 1, 1, 1);
        let hov = r.contains(mouse.0, mouse.1);
        self.canvas.round_rect_a(Rect::new(r.x, r.y + 4, r.w, r.h), 18.0, 0x000000, 0.30);
        self.canvas.round_rect_a(r, 18.0, 0x0D1524, 0.94);
        self.canvas.round_rect_stroke_a(r, 18.0, if hov { ACCENT } else { 0x3A4A6B }, 1.0, 0.8);
        let msk = "МОСКВА";
        let mw = f.f13b.text_width(msk);
        f.f13b.draw_clip(&mut self.canvas, r.x + (r.w - mw) / 2, r.y + 12, msk, TEXT_DIM, Some(r));
        let tw = f.f30b.text_width(&self.time_text);
        let tshown = if tw > r.w - 12 { &self.time_text[..] } else { &self.time_text[..] };
        let _ = tshown;
        let tx = r.x + (r.w - tw.min(r.w - 8)) / 2;
        f.f30b.draw_clip(&mut self.canvas, tx.max(r.x + 4), r.y + 34, &self.time_text, TEXT, Some(r));
        let wd = clock::fmt_date_full(now);
        let wshown = ui::fit_text(&f.f13, &wd, r.w - 16);
        f.f13.draw_clip(&mut self.canvas, r.x + 8, r.y + r.h - 28, &wshown, TEXT_DIM, Some(r));

        // --- виджет 4: система (1×1) ---
        let r = self.widget_rect(0, 2, 1, 1);
        let hov = r.contains(mouse.0, mouse.1);
        self.canvas.round_rect_a(Rect::new(r.x, r.y + 4, r.w, r.h), 18.0, 0x000000, 0.30);
        self.canvas.round_rect_a(r, 18.0, SURFACE, 0.94);
        self.canvas.round_rect_stroke_a(r, 18.0, if hov { ACCENT_DIM } else { BORDER_SOFT }, 1.0, 0.8);
        let (total, avail) = taskmgr::read_meminfo();
        let used = total.saturating_sub(avail);
        let pct = if total > 0 { used as f32 * 100.0 / total as f32 } else { 0.0 };
        let cpu_pct = (taskmgr::read_loadavg() / taskmgr::cpu_count() as f32 * 100.0).clamp(0.0, 100.0);
        f.f13b.draw_clip(&mut self.canvas, r.x + 12, r.y + 10, "СИСТЕМА", TEXT_MUTE, Some(r));
        f.f13.draw_clip(&mut self.canvas, r.x + 12, r.y + 30, &format!("ЦП  {:.0}%", cpu_pct), TEXT_DIM, Some(r));
        self.canvas.round_rect(Rect::new(r.x + 12, r.y + 48, r.w - 24, 5), 2.5, SURFACE_3);
        self.canvas.round_rect(Rect::new(r.x + 12, r.y + 48, (((r.w - 24) as f32) * cpu_pct / 100.0).max(3.0) as i32, 5), 2.5, ACCENT);
        f.f13.draw_clip(&mut self.canvas, r.x + 12, r.y + 60, &format!("Память {:.0}%", pct), TEXT_DIM, Some(r));
        self.canvas.round_rect(Rect::new(r.x + 12, r.y + 78, r.w - 24, 5), 2.5, SURFACE_3);
        self.canvas.round_rect(Rect::new(r.x + 12, r.y + 78, (((r.w - 24) as f32) * pct / 100.0).max(3.0) as i32, 5), 2.5, if pct < 70.0 { MINT } else { AMBER });
        f.f13.draw_clip(&mut self.canvas, r.x + 12, r.y + 90, &format!("{} процессов", taskmgr::count_procs()), TEXT_MUTE, Some(r));
        f.f13.draw_clip(&mut self.canvas, r.x + 12, r.y + 108, &format!("Аптайм {}", clock::fmt_duration(taskmgr::read_uptime())), TEXT_MUTE, Some(r));

        // --- виджет 5: файлы (1×1) ---
        let r = self.widget_rect(1, 2, 1, 1);
        let hov = r.contains(mouse.0, mouse.1);
        self.canvas.round_rect_a(Rect::new(r.x, r.y + 4, r.w, r.h), 18.0, 0x000000, 0.30);
        self.canvas.round_rect_a(r, 18.0, SURFACE, 0.94);
        self.canvas.round_rect_stroke_a(r, 18.0, if hov { ACCENT_DIM } else { BORDER_SOFT }, 1.0, 0.8);
        f.f13b.draw_clip(&mut self.canvas, r.x + 12, r.y + 10, "ФАЙЛЫ", TEXT_MUTE, Some(r));
        let items = [
            ("Документы", "/home/user/Documents"),
            ("Загрузки", "/home/user/Downloads"),
            ("Minecraft", "/home/user/.minecraft"),
        ];
        for (i, (name, path)) in items.iter().enumerate() {
            let iy = r.y + 34 + i as i32 * 30;
            let cnt = std::fs::read_dir(path).map(|rd| rd.count()).unwrap_or(0);
            if i == 2 {
                icons::minecraft_icon(&mut self.canvas, r.x as f32 + 24.0, iy as f32 + 10.0, 20.0);
            } else {
                icons::folder(&mut self.canvas, r.x as f32 + 24.0, iy as f32 + 10.0, 20.0);
            }
            f.f13.draw_clip(&mut self.canvas, r.x + 40, iy, name, TEXT, Some(r));
            f.f13.draw_clip(&mut self.canvas, r.x + 40, iy + 13, &format!("{} объектов", cnt), TEXT_MUTE, Some(r));
        }

        // --- виджет 6: заметки (1×1) ---
        let r = self.widget_rect(2, 2, 1, 1);
        let hov = r.contains(mouse.0, mouse.1);
        self.canvas.round_rect_a(Rect::new(r.x, r.y + 4, r.w, r.h), 18.0, 0x000000, 0.30);
        self.canvas.round_rect_a(r, 18.0, 0x1A2740, 0.90);
        self.canvas.round_rect_stroke_a(r, 18.0, if hov { MINT } else { 0x3A4A6B }, 1.0, 0.8);
        f.f13b.draw_clip(&mut self.canvas, r.x + 12, r.y + 10, "ЗАМЕТКИ", MINT, Some(r));
        let notes = ["Ctrl+S — сохранить", "Ctrl+O — открыть", "Ctrl+N — новый", "Enter · Tab"];
        for (i, n) in notes.iter().enumerate() {
            let shown = ui::fit_text(&f.f13, n, r.w - 24);
            f.f13.draw_clip(&mut self.canvas, r.x + 12, r.y + 34 + i as i32 * 20, &shown, TEXT_DIM, Some(r));
        }

        // --- виджет 7: Minecraft (1×1) ---
        let r = self.widget_rect(0, 3, 1, 1);
        let hov = r.contains(mouse.0, mouse.1);
        self.canvas.round_rect_a(Rect::new(r.x, r.y + 4, r.w, r.h), 18.0, 0x000000, 0.30);
        self.canvas.round_rect_a(r, 18.0, 0x1C2B3F, 0.94);
        self.canvas.round_rect_stroke_a(r, 18.0, if hov { 0x62C168 } else { 0x3A4A6B }, 1.0, 0.8);
        icons::minecraft_icon(&mut self.canvas, r.x as f32 + r.w as f32 / 2.0, r.y as f32 + 42.0, 46.0);
        let title = "Minecraft";
        let tw = f.f15b.text_width(title);
        f.f15b.draw_clip(&mut self.canvas, r.x + (r.w - tw) / 2, r.y + 70, title, TEXT, Some(r));
        let sub = "Java 17 · demo";
        let sw = f.f13.text_width(sub);
        f.f13.draw_clip(&mut self.canvas, r.x + (r.w - sw) / 2, r.y + 92, sub, TEXT_DIM, Some(r));
        let hint = "Открыть";
        let hw2 = f.f13.text_width(hint);
        f.f13.draw_clip(&mut self.canvas, r.x + (r.w - hw2) / 2, r.y + 112, hint, ACCENT, Some(r));

        // --- виджет 8: браузер (2×1) ---
        let r = self.widget_rect(1, 3, 2, 1);
        let hov = r.contains(mouse.0, mouse.1);
        self.canvas.round_rect_a(Rect::new(r.x, r.y + 4, r.w, r.h), 22.0, 0x000000, 0.30);
        self.canvas.round_rect_a(r, 22.0, SURFACE, 0.94);
        self.canvas.round_rect_stroke_a(r, 22.0, if hov { ACCENT_DIM } else { BORDER_SOFT }, 1.0, 0.8);
        icons::browser_icon(&mut self.canvas, r.x as f32 + 42.0, r.y as f32 + 46.0, 46.0);
        f.f15b.draw_clip(&mut self.canvas, r.x + 74, r.y + 24, "Браузер", TEXT, Some(r));
        f.f13.draw_clip(&mut self.canvas, r.x + 74, r.y + 44, "lumen://start · lumen://guide", TEXT_DIM, Some(r));
        f.f13.draw_clip(&mut self.canvas, r.x + 74, r.y + 62, "и HTML-файлы с диска", TEXT_MUTE, Some(r));
        let bw = f.f13b.text_width("Открыть") + 34;
        let btn = Rect::new(r.x + 74, r.y + 86, bw, 26);
        self.canvas.round_rect(btn, 13.0, if hov { 0x86ADFF } else { ACCENT });
        let label = "Открыть";
        let lw = f.f13b.text_width(label);
        f.f13b.draw(&mut self.canvas, btn.x + (btn.w - lw) / 2, btn.y + (btn.h - f.f13b.line_height) / 2, label, ACCENT_TEXT);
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
            // заголовок по центру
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
