//! Диспетчер задач: процессы из /proc, загрузка ЦП и памяти, завершение процессов.

use std::cmp::Ordering;
use std::collections::HashMap;
use std::fs;
use std::time::Instant;

use lumen_ui::{Canvas, Rect};

use crate::clock;
use crate::fonts::Fonts;
use crate::keys::{KeyEvent, KEY_DELETE, KEY_DOWN, KEY_ENTER, KEY_UP};
use crate::theme::*;
use crate::ui;

const ROW_H: i32 = 34;

#[derive(Clone)]
pub struct ProcInfo {
    pub pid: i32,
    pub name: String,
    pub cmd: String,
    pub state: char,
    pub cpu: f32,
    pub rss_kb: u64,
}

// ---------- вспомогательные функции (используются и виджетом «Система») ----------

pub fn read_meminfo() -> (u64, u64) {
    let s = fs::read_to_string("/proc/meminfo").unwrap_or_default();
    let mut total = 0u64;
    let mut avail = 0u64;
    let mut free = 0u64;
    for line in s.lines() {
        let mut it = line.split_whitespace();
        let key = it.next().unwrap_or("");
        let val: u64 = it.next().and_then(|v| v.parse().ok()).unwrap_or(0);
        match key {
            "MemTotal:" => total = val,
            "MemAvailable:" => avail = val,
            "MemFree:" => free = val,
            _ => {}
        }
    }
    if avail == 0 {
        avail = free;
    }
    (total, avail)
}

pub fn read_uptime() -> u64 {
    fs::read_to_string("/proc/uptime")
        .ok()
        .and_then(|s| {
            s.split_whitespace()
                .next()
                .and_then(|v| v.parse::<f64>().ok())
        })
        .unwrap_or(0.0) as u64
}

pub fn read_loadavg() -> f32 {
    fs::read_to_string("/proc/loadavg")
        .ok()
        .and_then(|s| {
            s.split_whitespace()
                .next()
                .and_then(|v| v.parse::<f32>().ok())
        })
        .unwrap_or(0.0)
}

pub fn cpu_count() -> usize {
    fs::read_to_string("/proc/stat")
        .map(|s| {
            s.lines()
                .filter(|l| l.starts_with("cpu") && !l.starts_with("cpu ") && !l.starts_with("cpu\t"))
                .count()
        })
        .unwrap_or(1)
        .max(1)
}

pub fn count_procs() -> usize {
    let mut n = 0usize;
    if let Ok(rd) = fs::read_dir("/proc") {
        for e in rd.flatten() {
            let fname = e.file_name().to_string_lossy().to_string();
            if !fname.chars().all(|c| c.is_ascii_digit()) {
                continue;
            }
            if e.path()
                .join("cmdline")
                .metadata()
                .map(|m| m.len() > 0)
                .unwrap_or(false)
            {
                n += 1;
            }
        }
    }
    n
}

fn read_cpu_total() -> (u64, u64) {
    let s = fs::read_to_string("/proc/stat").unwrap_or_default();
    if let Some(line) = s.lines().next() {
        if line.starts_with("cpu ") || line.starts_with("cpu\t") {
            let vals: Vec<u64> = line
                .split_whitespace()
                .skip(1)
                .filter_map(|v| v.parse().ok())
                .collect();
            let total: u64 = vals.iter().sum();
            let idle = vals.get(3).copied().unwrap_or(0) + vals.get(4).copied().unwrap_or(0);
            return (total, idle);
        }
    }
    (0, 0)
}

/// (имя, состояние, суммарные тики, starttime, rss в КБ)
fn parse_stat(pid: i32) -> Option<(String, char, u64, u64, u64)> {
    let s = fs::read_to_string(format!("/proc/{}/stat", pid)).ok()?;
    let open = s.find('(')?;
    let close = s.rfind(')')?;
    let name = s[open + 1..close].to_string();
    let rest: Vec<&str> = s[close + 2..].split_whitespace().collect();
    let state = rest.first()?.chars().next()?;
    let utime: u64 = rest.get(11)?.parse().ok()?;
    let stime: u64 = rest.get(12)?.parse().ok()?;
    let starttime: u64 = rest.get(19)?.parse().ok()?;
    let rss_pages: u64 = rest.get(21)?.parse().ok()?;
    Some((name, state, utime + stime, starttime, rss_pages * 4))
}

fn read_cmdline(pid: i32) -> String {
    match fs::read(format!("/proc/{}/cmdline", pid)) {
        Ok(bytes) => {
            let s: String = bytes
                .iter()
                .map(|&b| if b == 0 { ' ' } else { b as char })
                .collect();
            s.split_whitespace().collect::<Vec<_>>().join(" ")
        }
        Err(_) => String::new(),
    }
}

fn state_text(s: char) -> &'static str {
    match s {
        'R' => "Работает",
        'S' => "Сон",
        'D' => "Ожидание",
        'Z' => "Зомби",
        'T' => "Остановлен",
        't' => "Трассировка",
        'I' => "Простаивает",
        _ => "—",
    }
}

pub struct TaskMgrApp {
    pub procs: Vec<ProcInfo>,
    pub sel_pid: Option<i32>,
    pub scroll: usize,
    pub cpu_pct: f32,
    pub mem_total_kb: u64,
    pub mem_avail_kb: u64,
    pub uptime: u64,
    pub notice: String,
    last_refresh: Option<Instant>,
    prev_total: u64,
    prev_idle: u64,
    prev_proc: HashMap<i32, (u64, u64)>, // pid -> (starttime, ticks)
}

impl TaskMgrApp {
    pub fn new() -> TaskMgrApp {
        let mut app = TaskMgrApp {
            procs: Vec::new(),
            sel_pid: None,
            scroll: 0,
            cpu_pct: 0.0,
            mem_total_kb: 0,
            mem_avail_kb: 0,
            uptime: 0,
            notice: String::new(),
            last_refresh: None,
            prev_total: 0,
            prev_idle: 0,
            prev_proc: HashMap::new(),
        };
        app.refresh();
        app
    }

    pub fn refresh(&mut self) {
        let (total, idle) = read_cpu_total();
        let dt = total.saturating_sub(self.prev_total);
        let di = idle.saturating_sub(self.prev_idle);
        let cpu_pct = if self.last_refresh.is_some() && dt > 0 {
            ((dt.saturating_sub(di)) as f32 * 100.0 / dt as f32).clamp(0.0, 100.0)
        } else {
            0.0
        };
        let (mt, ma) = read_meminfo();
        self.mem_total_kb = mt;
        self.mem_avail_kb = ma;
        self.uptime = read_uptime();
        self.cpu_pct = cpu_pct;

        let mut new_prev: HashMap<i32, (u64, u64)> = HashMap::new();
        let mut list: Vec<ProcInfo> = Vec::new();
        if let Ok(rd) = fs::read_dir("/proc") {
            for e in rd.flatten() {
                let fname = e.file_name().to_string_lossy().to_string();
                if !fname.chars().all(|c| c.is_ascii_digit()) {
                    continue;
                }
                let pid: i32 = match fname.parse() {
                    Ok(p) => p,
                    Err(_) => continue,
                };
                let (name, state, ticks, start, rss_kb) = match parse_stat(pid) {
                    Some(v) => v,
                    None => continue,
                };
                let cmd = read_cmdline(pid);
                if cmd.is_empty() && pid != 1 {
                    continue; // потоки ядра
                }
                let pcpu = match self.prev_proc.get(&pid) {
                    Some((s0, t0)) if *s0 == start && dt > 0 => {
                        ((ticks.saturating_sub(*t0)) as f32 * 100.0 / dt as f32).min(100.0)
                    }
                    _ => 0.0,
                };
                new_prev.insert(pid, (start, ticks));
                list.push(ProcInfo {
                    pid,
                    name,
                    cmd,
                    state,
                    cpu: pcpu,
                    rss_kb,
                });
            }
        }
        list.sort_by(|a, b| {
            b.cpu
                .partial_cmp(&a.cpu)
                .unwrap_or(Ordering::Equal)
                .then_with(|| b.rss_kb.cmp(&a.rss_kb))
                .then_with(|| a.pid.cmp(&b.pid))
        });
        self.prev_proc = new_prev;
        self.prev_total = total;
        self.prev_idle = idle;
        self.last_refresh = Some(Instant::now());
        self.procs = list;
        if let Some(pid) = self.sel_pid {
            if !self.procs.iter().any(|p| p.pid == pid) {
                self.sel_pid = None;
            }
        }
    }

    pub fn poll(&mut self) -> bool {
        if self
            .last_refresh
            .map(|t| t.elapsed().as_millis() >= 1000)
            .unwrap_or(true)
        {
            self.refresh();
            true
        } else {
            false
        }
    }

    fn kill_selected(&mut self) {
        let pid = match self.sel_pid {
            Some(p) => p,
            None => {
                self.notice = "Выберите процесс в списке".to_string();
                return;
            }
        };
        if pid == 1 {
            self.notice = "PID 1 (lumen-init) завершить нельзя".to_string();
            return;
        }
        if pid == std::process::id() as i32 {
            self.notice = "Нельзя завершить саму оболочку".to_string();
            return;
        }
        let name = self
            .procs
            .iter()
            .find(|p| p.pid == pid)
            .map(|p| p.name.clone())
            .unwrap_or_default();
        let rc = unsafe { libc::kill(pid, libc::SIGTERM) };
        if rc == 0 {
            self.notice = format!("Отправлен SIGTERM → {} (PID {})", name, pid);
        } else {
            self.notice = format!(
                "Не удалось завершить {} (PID {}): {}",
                name,
                pid,
                std::io::Error::last_os_error()
            );
        }
        self.refresh();
    }

    // ---------- геометрия ----------
    fn card_rects(area: Rect) -> [Rect; 4] {
        let pad = 16;
        let gap = 10;
        let cw = (area.w - pad * 2 - gap * 3) / 4;
        [
            Rect::new(area.x + pad, area.y + 14, cw, 72),
            Rect::new(area.x + pad + (cw + gap), area.y + 14, cw, 72),
            Rect::new(area.x + pad + (cw + gap) * 2, area.y + 14, cw, 72),
            Rect::new(area.x + pad + (cw + gap) * 3, area.y + 14, cw, 72),
        ]
    }

    fn btn_refresh(area: Rect) -> Rect {
        Rect::new(area.x + 16, area.y + 98, 114, 32)
    }

    fn btn_kill(area: Rect) -> Rect {
        Rect::new(area.x + 16 + 114 + 8, area.y + 98, 200, 32)
    }

    fn table_rect(area: Rect) -> Rect {
        Rect::new(area.x + 16, area.y + 144, area.w - 32, area.h - 144 - 10)
    }

    fn visible_rows(table: Rect) -> usize {
        ((table.h - 34) / ROW_H).max(1) as usize
    }

    fn row_at(&self, area: Rect, x: i32, y: i32) -> Option<usize> {
        let t = Self::table_rect(area);
        let clip = Rect::new(t.x, t.y + 34, t.w, t.h - 34);
        if !clip.contains(x, y) {
            return None;
        }
        let vi = ((y - clip.y) / ROW_H) as usize;
        let idx = self.scroll + vi;
        if vi < Self::visible_rows(t) && idx < self.procs.len() {
            Some(idx)
        } else {
            None
        }
    }

    pub fn on_click(&mut self, x: i32, y: i32, area: Rect, _double: bool) {
        if Self::btn_refresh(area).contains(x, y) {
            self.refresh();
            self.notice = "Список процессов обновлён".to_string();
            return;
        }
        if Self::btn_kill(area).contains(x, y) {
            self.kill_selected();
            return;
        }
        if let Some(idx) = self.row_at(area, x, y) {
            self.sel_pid = Some(self.procs[idx].pid);
            self.notice.clear();
        }
    }

    pub fn on_key(&mut self, ev: &KeyEvent, area: Rect) {
        let t = Self::table_rect(area);
        let visible = Self::visible_rows(t);
        if self.procs.is_empty() {
            return;
        }
        let cur_idx = self
            .sel_pid
            .and_then(|pid| self.procs.iter().position(|p| p.pid == pid));
        match ev.code {
            KEY_DOWN => {
                let next = match cur_idx {
                    None => 0,
                    Some(i) => (i + 1).min(self.procs.len() - 1),
                };
                self.sel_pid = Some(self.procs[next].pid);
                if next >= self.scroll + visible {
                    self.scroll = next + 1 - visible;
                }
            }
            KEY_UP => {
                let next = match cur_idx {
                    None => 0,
                    Some(i) => i.saturating_sub(1),
                };
                self.sel_pid = Some(self.procs[next].pid);
                if next < self.scroll {
                    self.scroll = next;
                }
            }
            KEY_DELETE => self.kill_selected(),
            KEY_ENTER => {
                if self.sel_pid.is_none() {
                    self.sel_pid = Some(self.procs[0].pid);
                }
            }
            _ => {}
        }
    }

    pub fn on_wheel(&mut self, delta: i32, area: Rect) {
        let t = Self::table_rect(area);
        let visible = Self::visible_rows(t);
        let max_scroll = self.procs.len().saturating_sub(visible);
        if delta > 0 {
            self.scroll = self.scroll.saturating_sub(2);
        } else if delta < 0 {
            self.scroll = (self.scroll + 2).min(max_scroll);
        }
    }

    pub fn draw(&mut self, c: &mut Canvas, fonts: &Fonts, area: Rect, mouse: Option<(i32, i32)>) {
        if area.w < 520 || area.h < 260 {
            return;
        }
        let hov = |r: Rect| matches!(mouse, Some((mx, my)) if r.contains(mx, my));

        // --- сводка ---
        let cards = Self::card_rects(area);
        let used = self.mem_total_kb.saturating_sub(self.mem_avail_kb);
        let mem_pct = if self.mem_total_kb > 0 {
            used as f32 * 100.0 / self.mem_total_kb as f32
        } else {
            0.0
        };
        let vals = [
            (
                "ЦП",
                format!("{:.0}%", self.cpu_pct),
                Some((self.cpu_pct / 100.0, self.cpu_pct)),
                String::new(),
            ),
            (
                "ПАМЯТЬ",
                format!("{:.0}%", mem_pct),
                Some((mem_pct / 100.0, mem_pct)),
                format!(
                    "{:.1} / {:.1} ГБ",
                    used as f32 / 1048576.0,
                    self.mem_total_kb as f32 / 1048576.0
                ),
            ),
            ("ПРОЦЕССЫ", format!("{}", self.procs.len()), None, "в системе".to_string()),
            (
                "АПТАЙМ",
                clock::fmt_duration(self.uptime),
                None,
                "с момента загрузки".to_string(),
            ),
        ];
        for (i, (label, value, bar, sub)) in vals.iter().enumerate() {
            let r = cards[i];
            c.round_rect(r, 14.0, SURFACE_2);
            c.round_rect_stroke(r, 14.0, BORDER_SOFT, 1.0);
            fonts
                .f13b
                .draw_clip(c, r.x + 14, r.y + 10, label, TEXT_MUTE, Some(r));
            fonts
                .f22b
                .draw_clip(c, r.x + 14, r.y + 26, value, TEXT, Some(r));
            if let Some((frac, pct)) = bar {
                let bw = r.w - 28;
                let by = r.y + 56;
                c.round_rect(Rect::new(r.x + 14, by, bw, 5), 2.5, SURFACE_3);
                let fw = ((bw as f32) * frac.clamp(0.0, 1.0)) as i32;
                if fw > 0 {
                    let col = if *pct < 50.0 {
                        MINT
                    } else if *pct < 85.0 {
                        AMBER
                    } else {
                        DANGER
                    };
                    c.round_rect(Rect::new(r.x + 14, by, fw.max(3), 5), 2.5, col);
                }
            } else if !sub.is_empty() {
                fonts
                    .f13
                    .draw_clip(c, r.x + 14, r.y + 52, sub, TEXT_DIM, Some(r));
            }
        }
        // мелкая подпись памяти — справа в карточке
        if mem_pct >= 0.0 && cards[1].w > 140 {
            fonts.f13.draw_right(
                c,
                cards[1].right() - 12,
                cards[1].y + 14,
                &vals[1].3,
                TEXT_MUTE,
                cards[1],
            );
        }

        // --- кнопки ---
        let br = Self::btn_refresh(area);
        let bk = Self::btn_kill(area);
        ui::button(c, &fonts.f13b, br, "Обновить", ui::Btn::Ghost, hov(br), true);
        ui::button(
            c,
            &fonts.f13b,
            bk,
            "Завершить процесс",
            ui::Btn::Ghost,
            hov(bk),
            self.sel_pid.is_some(),
        );
        if !self.notice.is_empty() {
            let nclip = Rect::new(bk.right() + 12, area.y + 98, area.right() - bk.right() - 28, 32);
            let shown = ui::fit_text(&fonts.f13, &self.notice, nclip.w);
            fonts.f13.draw_clip(
                c,
                nclip.x,
                area.y + 98 + (32 - fonts.f13.line_height) / 2,
                &shown,
                AMBER,
                Some(nclip),
            );
        }

        // --- таблица ---
        let t = Self::table_rect(area);
        let visible = Self::visible_rows(t);
        if self.procs.len() > visible {
            self.scroll = self.scroll.min(self.procs.len() - visible);
        } else {
            self.scroll = 0;
        }
        let head = Rect::new(t.x, t.y, t.w, 34);
        c.round_rect(head, 10.0, SURFACE_2);
        let cols = [
            (14, "PID"),
            (74, "Процесс"),
            (270, "ЦП"),
            (346, "Память"),
            (452, "Состояние"),
            (574, "Команда"),
        ];
        for (dx, label) in cols.iter() {
            if *dx + 70 < t.w {
                let clip = Rect::new(t.x + *dx, head.y, t.w - *dx - 8, head.h);
                fonts.f13b.draw_clip(
                    c,
                    clip.x,
                    head.y + (head.h - fonts.f13b.line_height) / 2,
                    label,
                    TEXT_MUTE,
                    Some(clip),
                );
            }
        }
        let clip = Rect::new(t.x, t.y + 34, t.w, t.h - 34);
        if self.procs.is_empty() {
            fonts
                .f15
                .draw(c, t.x + 18, clip.y + 20, "Нет данных о процессах", TEXT_MUTE);
        }
        for vi in 0..visible {
            let idx = self.scroll + vi;
            if idx >= self.procs.len() {
                break;
            }
            let p = &self.procs[idx];
            let row = Rect::new(t.x + 4, clip.y + vi as i32 * ROW_H, t.w - 8, ROW_H - 4);
            let hovered = matches!(mouse, Some((mx, my)) if row.contains(mx, my));
            let selected = self.sel_pid == Some(p.pid);
            if selected {
                c.round_rect_a_clip(row, 8.0, ACCENT_SOFT, 1.0, clip);
            } else if hovered {
                c.round_rect_a_clip(row, 8.0, SURFACE_2, 0.75, clip);
            }
            let ty = row.y + (row.h - fonts.f15.line_height) / 2;
            let c1 = Rect::new(t.x + 14, row.y, 56, row.h);
            fonts
                .f13
                .draw_clip(c, c1.x, ty + 2, &format!("{}", p.pid), TEXT_DIM, Some(c1));

            let c2 = Rect::new(t.x + 74, row.y, 190, row.h);
            let name = ui::fit_text(&fonts.f15, &p.name, c2.w);
            fonts.f15.draw_clip(c, c2.x, ty, &name, TEXT, Some(c2));

            let c3 = Rect::new(t.x + 270, row.y, 66, row.h);
            let cpu_col = if p.cpu >= 50.0 {
                DANGER
            } else if p.cpu >= 10.0 {
                AMBER
            } else if p.cpu > 0.0 {
                MINT
            } else {
                TEXT_MUTE
            };
            fonts.f13.draw_right(
                c,
                c3.right() - 8,
                ty + 2,
                &format!("{:.0}%", p.cpu),
                cpu_col,
                c3,
            );

            let c4 = Rect::new(t.x + 346, row.y, 98, row.h);
            let mem = if p.rss_kb >= 1024 {
                format!("{:.1} МБ", p.rss_kb as f32 / 1024.0)
            } else {
                format!("{} КБ", p.rss_kb)
            };
            fonts.f13.draw_right(c, c4.right() - 8, ty + 2, &mem, TEXT_DIM, c4);

            let c5 = Rect::new(t.x + 452, row.y, 112, row.h);
            fonts
                .f13
                .draw_clip(c, c5.x, ty + 2, state_text(p.state), TEXT_DIM, Some(c5));

            if t.w > 640 {
                let c6 = Rect::new(t.x + 574, row.y, t.w - 574 - 10, row.h);
                let cmd = ui::fit_text(&fonts.f13, &p.cmd, c6.w);
                fonts
                    .f13
                    .draw_clip(c, c6.x, ty + 2, &cmd, TEXT_MUTE, Some(c6));
            }
        }

        // --- полоса прокрутки ---
        if self.procs.len() > visible {
            let track_x = t.right() - 4;
            let track_y = clip.y + 4;
            let track_h = clip.h - 10;
            c.round_rect(Rect::new(track_x, track_y, 4, track_h), 2.0, BORDER_SOFT);
            let max_s = (self.procs.len() - visible).max(1);
            let thumb_h =
                ((track_h as f32) * visible as f32 / self.procs.len() as f32).max(22.0) as i32;
            let thumb_y = track_y
                + ((track_h - thumb_h) as f32 * self.scroll as f32 / max_s as f32) as i32;
            c.round_rect(Rect::new(track_x, thumb_y, 4, thumb_h), 2.0, ACCENT_DIM);
        }
    }
}
