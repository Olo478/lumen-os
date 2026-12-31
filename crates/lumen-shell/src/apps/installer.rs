//! Установщик Lumen OS на диск: выбор диска, предупреждение об удалении данных,
//! подтверждение, разметка (MBR + extlinux в BIOS или GPT + FAT32 ESP + GRUB в UEFI),
//! форматирование ext4, копирование системы, установка загрузчика и перезагрузка.

use std::fs::{self, File, OpenOptions};
use std::io::{Seek, SeekFrom, Write};
use std::os::unix::fs::{symlink, PermissionsExt};
use std::path::Path;
use std::process::Command;
use std::sync::mpsc::{self, Receiver, TryRecvError};
use std::time::{Duration, Instant};

use lumen_ui::{Canvas, Rect};

use crate::fonts::Fonts;
use crate::icons;
use crate::theme::*;
use crate::ui;

#[derive(Clone)]
pub struct DiskInfo {
    pub dev: String,
    pub name: String,
    pub model: String,
    pub size_bytes: u64,
    pub parts: Vec<(String, u64)>,
    pub mounted: bool,
}

enum Msg {
    Progress(f32, String),
    Done(Result<(), String>),
}

#[derive(Clone, Copy, PartialEq)]
enum Stage {
    Choose,
    Confirm,
    Installing,
    Done,
    Failed,
}

pub struct InstallerApp {
    stage: Stage,
    disks: Vec<DiskInfo>,
    sel: Option<usize>,
    agree: bool,
    progress: f32,
    status: String,
    error: String,
    rx: Option<Receiver<Msg>>,
    pub reboot_request: bool,
    inst_dev: String,
    uefi: bool,
}

fn human_size(n: u64) -> String {
    const KB: f64 = 1024.0;
    let f = n as f64;
    if f < KB * KB {
        format!("{:.1} КБ", f / KB)
    } else if f < KB * KB * KB {
        format!("{:.1} МБ", f / (KB * KB))
    } else {
        format!("{:.1} ГБ", f / (KB * KB * KB))
    }
}

fn scan_disks() -> Vec<DiskInfo> {
    let mut out = Vec::new();
    let mounts = fs::read_to_string("/proc/mounts").unwrap_or_default();
    if let Ok(rd) = fs::read_dir("/sys/block") {
        for e in rd.flatten() {
            let name = e.file_name().to_string_lossy().to_string();
            if name.starts_with("loop")
                || name.starts_with("ram")
                || name.starts_with("sr")
                || name.starts_with("dm-")
                || name.starts_with("zram")
                || name.starts_with("nbd")
                || name.starts_with("md")
            {
                continue;
            }
            let dir = e.path();
            let sectors: u64 = fs::read_to_string(dir.join("size"))
                .ok()
                .and_then(|s| s.trim().parse().ok())
                .unwrap_or(0);
            if sectors == 0 {
                continue;
            }
            let size_bytes = sectors * 512;
            let mut model = fs::read_to_string(dir.join("device/model"))
                .unwrap_or_default()
                .trim()
                .to_string();
            if model.is_empty() {
                model = fs::read_to_string(dir.join("device/name"))
                    .unwrap_or_default()
                    .trim()
                    .to_string();
            }
            if model.is_empty() {
                model = if name.starts_with("nvme") {
                    "NVMe".to_string()
                } else if name.starts_with("vd") {
                    "VirtIO".to_string()
                } else if name.starts_with("sd") {
                    "SCSI/SATA".to_string()
                } else {
                    "Диск".to_string()
                };
            }
            let mut parts = Vec::new();
            if let Ok(rd2) = fs::read_dir(&dir) {
                for p in rd2.flatten() {
                    let pn = p.file_name().to_string_lossy().to_string();
                    if pn != name && p.path().join("partition").exists() {
                        let ps: u64 = fs::read_to_string(p.path().join("size"))
                            .ok()
                            .and_then(|s| s.trim().parse().ok())
                            .unwrap_or(0)
                            * 512;
                        parts.push((pn, ps));
                    }
                }
            }
            parts.sort();
            let prefix = format!("/dev/{}", name);
            let mounted = mounts.lines().any(|l| {
                l.split_whitespace()
                    .next()
                    .map(|d| d == prefix || d.starts_with(&prefix))
                    .unwrap_or(false)
            });
            out.push(DiskInfo {
                dev: format!("/dev/{}", name),
                name,
                model,
                size_bytes,
                parts,
                mounted,
            });
        }
    }
    out.sort_by(|a, b| a.dev.cmp(&b.dev));
    out
}

impl InstallerApp {
    pub fn new() -> InstallerApp {
        InstallerApp {
            stage: Stage::Choose,
            disks: scan_disks(),
            sel: None,
            agree: false,
            progress: 0.0,
            status: String::new(),
            error: String::new(),
            rx: None,
            reboot_request: false,
            inst_dev: String::new(),
            uefi: Path::new("/sys/firmware/efi").exists(),
        }
    }

    fn refresh(&mut self) {
        self.disks = scan_disks();
        if self.sel.map(|i| i >= self.disks.len()).unwrap_or(false) {
            self.sel = None;
        }
    }

    fn mode_label(&self) -> &'static str {
        if self.uefi {
            "UEFI"
        } else {
            "BIOS"
        }
    }

    fn disk_row_rect(area: Rect, i: usize) -> Rect {
        Rect::new(area.x + 24, area.y + 128 + i as i32 * 58, area.w - 48, 52)
    }

    fn btn_rect(area: Rect, index: usize, count: usize, w: i32) -> Rect {
        let gap = 12;
        let total = count as i32 * w + (count as i32 - 1) * gap;
        let x0 = area.right() - 24 - total;
        Rect::new(
            x0 + index as i32 * (w + gap),
            area.bottom() - 58,
            w,
            38,
        )
    }

    fn check_rect(area: Rect) -> Rect {
        Rect::new(area.x + 30, area.y + 246, 22, 22)
    }

    fn start_install(&mut self) {
        let idx = match self.sel {
            Some(i) => i,
            None => return,
        };
        let dev = self.disks[idx].dev.clone();
        self.inst_dev = dev.clone();
        let (tx, rx) = mpsc::channel();
        self.rx = Some(rx);
        self.stage = Stage::Installing;
        self.progress = 0.0;
        self.status = "Подготовка…".to_string();
        let uefi = self.uefi;
        std::thread::spawn(move || {
            let res = run_install(&dev, uefi, &tx);
            let _ = tx.send(Msg::Done(res));
        });
    }

    pub fn poll(&mut self) -> bool {
        let mut dirty = false;
        if let Some(rx) = &self.rx {
            loop {
                match rx.try_recv() {
                    Ok(Msg::Progress(p, s)) => {
                        self.progress = p;
                        self.status = s;
                        dirty = true;
                    }
                    Ok(Msg::Done(res)) => {
                        match res {
                            Ok(()) => {
                                self.progress = 100.0;
                                self.stage = Stage::Done;
                            }
                            Err(e) => {
                                self.error = e;
                                self.stage = Stage::Failed;
                            }
                        }
                        self.rx = None;
                        dirty = true;
                        break;
                    }
                    Err(TryRecvError::Empty) => break,
                    Err(TryRecvError::Disconnected) => {
                        if self.stage == Stage::Installing {
                            self.error = "Процесс установки неожиданно завершился".to_string();
                            self.stage = Stage::Failed;
                        }
                        self.rx = None;
                        dirty = true;
                        break;
                    }
                }
            }
        }
        dirty
    }

    pub fn on_key(&mut self, ev: &crate::keys::KeyEvent, _area: Rect) {
        use crate::keys::{KEY_BACKSPACE, KEY_ENTER, KEY_ESC};
        if ev.code == KEY_ESC || ev.code == KEY_BACKSPACE {
            match self.stage {
                Stage::Choose => {}
                Stage::Confirm => {
                    self.stage = Stage::Choose;
                    self.agree = false;
                }
                Stage::Failed => self.stage = Stage::Choose,
                _ => {}
            }
        } else if ev.code == KEY_ENTER {
            match self.stage {
                Stage::Choose => {
                    if self.sel.is_some() {
                        self.stage = Stage::Confirm;
                        self.agree = false;
                    }
                }
                Stage::Confirm => {
                    if self.agree {
                        self.start_install();
                    }
                }
                _ => {}
            }
        }
    }

    pub fn on_click(&mut self, x: i32, y: i32, area: Rect, _fonts: &Fonts) {
        match self.stage {
            Stage::Choose => {
                for i in 0..self.disks.len() {
                    if Self::disk_row_rect(area, i).contains(x, y) {
                        self.sel = Some(i);
                        self.agree = false;
                        return;
                    }
                }
                let b_refresh = Self::btn_rect(area, 0, 2, 170);
                let b_next = Self::btn_rect(area, 1, 2, 190);
                if b_refresh.contains(x, y) {
                    self.refresh();
                } else if b_next.contains(x, y) && self.sel.is_some() {
                    self.stage = Stage::Confirm;
                    self.agree = false;
                }
            }
            Stage::Confirm => {
                if Self::check_rect(area).contains(x, y) {
                    self.agree = !self.agree;
                    return;
                }
                let b_back = Self::btn_rect(area, 0, 2, 170);
                let b_inst = Self::btn_rect(area, 1, 2, 240);
                if b_back.contains(x, y) {
                    self.stage = Stage::Choose;
                    self.agree = false;
                } else if b_inst.contains(x, y) && self.agree {
                    self.start_install();
                }
            }
            Stage::Installing => {}
            Stage::Done => {
                let b = Self::btn_rect(area, 0, 1, 220);
                if b.contains(x, y) {
                    self.reboot_request = true;
                }
            }
            Stage::Failed => {
                let b = Self::btn_rect(area, 0, 1, 170);
                if b.contains(x, y) {
                    self.stage = Stage::Choose;
                }
            }
        }
    }

    fn draw_wrapped(
        &self,
        c: &mut Canvas,
        font: &lumen_ui::Font,
        x: i32,
        y: i32,
        max_w: i32,
        text: &str,
        color: u32,
        max_lines: usize,
    ) -> i32 {
        let mut cy = y;
        let mut lines = 0;
        for para in text.split('\n') {
            let mut cur = String::new();
            for word in para.split_whitespace() {
                let cand = if cur.is_empty() {
                    word.to_string()
                } else {
                    format!("{} {}", cur, word)
                };
                if font.text_width(&cand) > max_w && !cur.is_empty() {
                    font.draw(c, x, cy, &cur, color);
                    cy += font.line_height + 3;
                    lines += 1;
                    cur = word.to_string();
                    if lines >= max_lines {
                        return cy;
                    }
                } else {
                    cur = cand;
                }
            }
            if !cur.is_empty() {
                font.draw(c, x, cy, &cur, color);
                cy += font.line_height + 3;
                lines += 1;
            }
            if lines >= max_lines {
                break;
            }
        }
        cy
    }

    pub fn draw(&mut self, c: &mut Canvas, fonts: &Fonts, area: Rect, mouse: Option<(i32, i32)>) {
        // фон окна
        c.fill_rect(area.x, area.y, area.w, area.h, PANEL_DARK);

        // шапка
        icons::installer_icon(c, (area.x + 44) as f32, (area.y + 42) as f32, 40.0);
        fonts
            .f22b
            .draw(c, area.x + 76, area.y + 18, "Установка Lumen OS", TEXT);
        let sub = match self.stage {
            Stage::Choose => format!(
                "Выберите диск, на который установить систему ({})",
                self.mode_label()
            ),
            Stage::Confirm => "Подтвердите удаление данных на выбранном диске".to_string(),
            Stage::Installing => "Идёт установка — не выключайте компьютер".to_string(),
            Stage::Done => "Установка завершена".to_string(),
            Stage::Failed => "Установка не удалась".to_string(),
        };
        fonts.f13.draw(c, area.x + 78, area.y + 48, &sub, TEXT_DIM);
        c.fill_rect(area.x, area.y + 80, area.w, 1, BORDER_SOFT);

        let m = mouse;
        match self.stage {
            Stage::Choose => {
                fonts.f15b.draw(
                    c,
                    area.x + 24,
                    area.y + 96,
                    &format!("Диски для установки ({})", self.disks.len()),
                    TEXT,
                );
                if self.disks.is_empty() {
                    fonts.f15.draw(
                        c,
                        area.x + 24,
                        area.y + 140,
                        "Диски не найдены. Подключите диск к виртуальной машине и нажмите «Обновить».",
                        TEXT_MUTE,
                    );
                }
                let max_rows = ((area.h - 128 - 92) / 58).max(1) as usize;
                for (i, d) in self.disks.iter().enumerate().take(max_rows) {
                    let r = Self::disk_row_rect(area, i);
                    let selected = self.sel == Some(i);
                    let hov = matches!(m, Some((mx, my)) if r.contains(mx, my));
                    if selected {
                        c.round_rect(r, 12.0, ACCENT_SOFT);
                        c.round_rect_stroke(r, 12.0, ACCENT, 1.5);
                    } else if hov {
                        c.round_rect(r, 12.0, SURFACE_2);
                    } else {
                        c.round_rect(r, 12.0, SURFACE);
                    }
                    // радиокнопка
                    let (rx, ry) = (r.x + 24, r.y + r.h / 2);
                    c.circle_stroke(rx as f32, ry as f32, 8.0, 1.8, if selected { ACCENT } else { TEXT_MUTE });
                    if selected {
                        c.circle(rx as f32, ry as f32, 4.0, ACCENT);
                    }
                    icons::drive_icon(c, (r.x + 62) as f32, ry as f32, 24.0);
                    fonts
                        .f15b
                        .draw(c, r.x + 88, r.y + 8, &d.dev, TEXT);
                    let sz = human_size(d.size_bytes);
                    fonts.f13.draw_right(c, r.right() - 16, r.y + 8, &sz, TEXT, r);
                    let mut info = format!("{} · {}", d.model, sz);
                    if !d.parts.is_empty() {
                        info = format!("{} · разделов: {}", info, d.parts.len());
                    }
                    if d.mounted {
                        info.push_str(" · используется");
                    }
                    fonts.f13.draw_clip(c, r.x + 88, r.y + 30, &info, TEXT_DIM, Some(r));
                    if selected {
                        icons::check_icon(c, (r.right() - 24) as f32, ry as f32, 8.0, ACCENT);
                    }
                }
                let b_ref = Self::btn_rect(area, 0, 2, 170);
                let b_next = Self::btn_rect(area, 1, 2, 190);
                let h_ref = matches!(m, Some((mx, my)) if b_ref.contains(mx, my));
                let h_next = matches!(m, Some((mx, my)) if b_next.contains(mx, my));
                ui::button(c, &fonts.f15b, b_ref, "Обновить", ui::Btn::Ghost, h_ref, true);
                ui::button(c, &fonts.f15b, b_next, "Далее ›", ui::Btn::Primary, h_next, self.sel.is_some());
            }
            Stage::Confirm => {
                let d = self.sel.and_then(|i| self.disks.get(i).cloned());
                if let Some(d) = d {
                    let warn = Rect::new(area.x + 24, area.y + 94, area.w - 48, 128);
                    c.round_rect(warn, 12.0, 0x2C1B22);
                    c.round_rect_stroke(warn, 12.0, DANGER, 1.5);
                    c.circle((warn.x + 32) as f32, (warn.y + 32) as f32, 14.0, DANGER);
                    fonts
                        .f17b
                        .draw(c, warn.x + 30 - 2, warn.y + 24, "!", ACCENT_TEXT);
                    fonts.f17b.draw(
                        c,
                        warn.x + 58,
                        warn.y + 16,
                        "Внимание! Все данные на диске будут удалены",
                        DANGER,
                    );
                    let l1 = format!(
                        "Диск: {} — {} ({})",
                        d.dev,
                        d.model,
                        human_size(d.size_bytes)
                    );
                    fonts.f15.draw(c, warn.x + 58, warn.y + 48, &l1, TEXT);
                    if !d.parts.is_empty() {
                        let names: Vec<String> = d.parts.iter().map(|p| format!("/dev/{}", p.0)).collect();
                        let l2 = format!("Будут удалены разделы: {}", names.join(", "));
                        fonts.f13.draw(c, warn.x + 58, warn.y + 72, &l2, TEXT_DIM);
                    }
                    let l3 = if self.uefi {
                        "GPT: раздел EFI (FAT32), ext4 и загрузчик GRUB. Все данные на диске будут потеряны безвозвратно."
                    } else {
                        "Таблица разделов будет перезаписана, все файлы на этом диске будут потеряны безвозвратно."
                    };
                    self.draw_wrapped(c, &fonts.f13, warn.x + 58, warn.y + 94, warn.w - 76, l3, TEXT_DIM, 2);

                    // чекбокс
                    let cr = Self::check_rect(area);
                    let hov = matches!(m, Some((mx, my)) if cr.inset(-4).contains(mx, my));
                    c.round_rect(cr, 5.0, if self.agree { ACCENT } else { FIELD });
                    c.round_rect_stroke(cr, 5.0, if hov { ACCENT } else { BORDER }, 1.5);
                    if self.agree {
                        icons::check_icon(c, (cr.x + 11) as f32, (cr.y + 11) as f32, 6.0, ACCENT_TEXT);
                    }
                    fonts.f15.draw(
                        c,
                        cr.right() + 12,
                        cr.y + (cr.h - fonts.f15.line_height) / 2,
                        "Я понимаю, что все данные на диске будут удалены безвозвратно",
                        TEXT,
                    );

                    let b_back = Self::btn_rect(area, 0, 2, 170);
                    let b_inst = Self::btn_rect(area, 1, 2, 240);
                    let h1 = matches!(m, Some((mx, my)) if b_back.contains(mx, my));
                    let h2 = matches!(m, Some((mx, my)) if b_inst.contains(mx, my));
                    ui::button(c, &fonts.f15b, b_back, "‹ Назад", ui::Btn::Ghost, h1, true);
                    ui::button(
                        c,
                        &fonts.f15b,
                        b_inst,
                        "Установить Lumen OS",
                        ui::Btn::Primary,
                        h2,
                        self.agree,
                    );
                }
            }
            Stage::Installing => {
                let bw = 520;
                let bx = area.x + (area.w - bw) / 2;
                let by = area.y + 150;
                fonts.f15b.draw(c, bx, by - 34, &self.status, TEXT);
                let bar = Rect::new(bx, by, bw, 14);
                c.round_rect(bar, 7.0, SURFACE_2);
                let frac = (self.progress / 100.0).clamp(0.0, 1.0);
                if frac > 0.0 {
                    let fw = ((bw as f32) * frac).max(10.0) as i32;
                    c.round_rect(Rect::new(bx, by, fw, 14), 7.0, ACCENT);
                }
                let pct = format!("{}%", self.progress.clamp(0.0, 100.0) as i32);
                fonts.f13.draw(c, bx + bw + 10, by - 4, &pct, TEXT_DIM);
                fonts
                    .f13
                    .draw(c, bx, by + 34, "Не выключайте компьютер и не запускайте другие программы.", TEXT_MUTE);
            }
            Stage::Done => {
                let cx = area.x + area.w / 2;
                c.circle(cx as f32, (area.y + 150) as f32, 34.0, MINT);
                icons::check_icon(c, cx as f32, (area.y + 150) as f32, 16.0, ACCENT_TEXT);
                let t = "Установка завершена!";
                let tw = fonts.f22b.text_width(t);
                fonts.f22b.draw(c, cx - tw / 2, area.y + 200, t, TEXT);
                let msg1 = format!("Lumen OS установлена на диск {}.", self.inst_dev);
                let mw = fonts.f15.text_width(&msg1);
                fonts.f15.draw(c, cx - mw / 2, area.y + 240, &msg1, TEXT_DIM);
                let msg2 = "Извлеките установочный носитель (ISO) и нажмите «Перезагрузить».";
                let mw2 = fonts.f13.text_width(msg2);
                fonts.f13.draw(c, cx - mw2 / 2, area.y + 266, msg2, TEXT_MUTE);
                let b = Self::btn_rect(area, 0, 1, 220);
                let h = matches!(m, Some((mx, my)) if b.contains(mx, my));
                ui::button(c, &fonts.f15b, b, "Перезагрузить", ui::Btn::Primary, h, true);
            }
            Stage::Failed => {
                fonts.f17b.draw(c, area.x + 28, area.y + 100, "Не удалось завершить установку", DANGER);
                let e = self.error.clone();
                self.draw_wrapped(c, &fonts.f15, area.x + 28, area.y + 136, area.w - 56, &e, TEXT_DIM, 5);
                let b = Self::btn_rect(area, 0, 1, 170);
                let h = matches!(m, Some((mx, my)) if b.contains(mx, my));
                ui::button(c, &fonts.f15b, b, "‹ Назад", ui::Btn::Ghost, h, true);
            }
        }
    }
}

// ---------------- установка ----------------

fn part_num(dev: &str, n: u32) -> String {
    let name = dev.rsplit('/').next().unwrap_or(dev);
    if name.starts_with("nvme")
        || name.starts_with("mmcblk")
        || name.chars().last().map(|c| c.is_ascii_digit()).unwrap_or(false)
    {
        format!("{}p{}", dev, n)
    } else {
        format!("{}{}", dev, n)
    }
}

fn crc32(data: &[u8]) -> u32 {
    let mut crc: u32 = 0xFFFF_FFFF;
    for &b in data {
        crc ^= b as u32;
        for _ in 0..8 {
            let m = (crc & 1) != 0;
            crc >>= 1;
            if m {
                crc ^= 0xEDB8_8320;
            }
        }
    }
    !crc
}

const GPT_TYPE_ESP: [u8; 16] = [
    0x28, 0x73, 0x2A, 0xC1, 0x1F, 0xF8, 0xD2, 0x11, 0xBA, 0x4B, 0x00, 0xA0, 0xC9, 0x3E, 0xC9, 0x3B,
];
const GPT_TYPE_LINUX: [u8; 16] = [
    0xAF, 0x3D, 0xC6, 0x0F, 0x83, 0x84, 0x72, 0x47, 0x8E, 0x79, 0x3D, 0x69, 0xD8, 0x47, 0x7D, 0xE4,
];

fn make_guid(seed: u64) -> [u8; 16] {
    let mut x = seed.wrapping_mul(0x9E37_79B9_7F4A_7C15) | 1;
    let mut out = [0u8; 16];
    for chunk in out.chunks_mut(8) {
        x ^= x << 13;
        x ^= x >> 7;
        x ^= x << 17;
        chunk.copy_from_slice(&x.to_le_bytes());
    }
    out[7] = (out[7] & 0x0F) | 0x40;
    out[8] = (out[8] & 0x3F) | 0x80;
    out
}

fn put_u32(buf: &mut [u8], off: usize, v: u32) {
    buf[off..off + 4].copy_from_slice(&v.to_le_bytes());
}

fn put_u64(buf: &mut [u8], off: usize, v: u64) {
    buf[off..off + 8].copy_from_slice(&v.to_le_bytes());
}

fn gpt_entry(
    buf: &mut [u8],
    idx: usize,
    type_guid: &[u8; 16],
    part_guid: &[u8; 16],
    first: u64,
    last: u64,
    name: &str,
) {
    let e = &mut buf[idx * 128..(idx + 1) * 128];
    e[0..16].copy_from_slice(type_guid);
    e[16..32].copy_from_slice(part_guid);
    e[32..40].copy_from_slice(&first.to_le_bytes());
    e[40..48].copy_from_slice(&last.to_le_bytes());
    let mut i = 0usize;
    for ch in name.encode_utf16() {
        if i >= 36 {
            break;
        }
        e[56 + i * 2..58 + i * 2].copy_from_slice(&ch.to_le_bytes());
        i += 1;
    }
}

fn gpt_header(
    current: u64,
    backup: u64,
    first_usable: u64,
    last_usable: u64,
    disk_guid: &[u8; 16],
    entries_lba: u64,
    entries_crc: u32,
) -> [u8; 512] {
    let mut h = [0u8; 512];
    h[0..8].copy_from_slice(b"EFI PART");
    put_u32(&mut h, 8, 0x0001_0000);
    put_u32(&mut h, 12, 92);
    put_u64(&mut h, 24, current);
    put_u64(&mut h, 32, backup);
    put_u64(&mut h, 40, first_usable);
    put_u64(&mut h, 48, last_usable);
    h[56..72].copy_from_slice(disk_guid);
    put_u64(&mut h, 72, entries_lba);
    put_u32(&mut h, 80, 128);
    put_u32(&mut h, 84, 128);
    put_u32(&mut h, 88, entries_crc);
    let crc = crc32(&h[..92]);
    put_u32(&mut h, 16, crc);
    h
}

/// GPT: защитный MBR, основной и резервный заголовки, таблица разделов
/// (раздел 1 — EFI System FAT32, раздел 2 — Linux ext4), затем BLKRRPART.
fn write_gpt(dev: &str, esp_part: &str, root_part: &str) -> Result<(), String> {
    let name = dev.rsplit('/').next().unwrap_or(dev);
    let sectors: u64 = fs::read_to_string(format!("/sys/block/{}/size", name))
        .map_err(|e| format!("не удалось узнать размер диска: {}", e))?
        .trim()
        .parse()
        .map_err(|e| format!("размер диска: {}", e))?;
    const ESP_START: u64 = 2048;
    const ESP_SECTORS: u64 = 131072; // 64 МиБ
    const ROOT_START: u64 = ESP_START + ESP_SECTORS;
    let last_usable = sectors.saturating_sub(34);
    if sectors < ROOT_START + 8192 || last_usable <= ROOT_START + 2048 {
        return Err("диск слишком мал для установки".to_string());
    }
    let esp_last = ROOT_START - 1;
    let root_last = last_usable;

    let mut entries = vec![0u8; 128 * 128];
    let now = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_nanos() as u64)
        .unwrap_or(0x1234_5678_9ABC_DEF0);
    let seed = now ^ ((std::process::id() as u64) << 32) ^ sectors;
    let disk_guid = make_guid(seed ^ 0xA5A5_5A5A_F0F0_0F0F);
    gpt_entry(&mut entries, 0, &GPT_TYPE_ESP, &make_guid(seed ^ 1), ESP_START, esp_last, "EFI System");
    gpt_entry(&mut entries, 1, &GPT_TYPE_LINUX, &make_guid(seed ^ 2), ROOT_START, root_last, "Lumen OS Root");
    let entries_crc = crc32(&entries);

    let mut mbr = vec![0u8; 512];
    let e = &mut mbr[446..462];
    e[0] = 0x00;
    e[1] = 0x00;
    e[2] = 0x02;
    e[3] = 0x00;
    e[4] = 0xEE;
    e[5] = 0xFF;
    e[6] = 0xFF;
    e[7] = 0xFF;
    e[8..12].copy_from_slice(&1u32.to_le_bytes());
    let prot_size = (sectors - 1).min(u32::MAX as u64) as u32;
    e[12..16].copy_from_slice(&prot_size.to_le_bytes());
    mbr[510] = 0x55;
    mbr[511] = 0xAA;

    let first_usable: u64 = 34;
    let pri = gpt_header(1, sectors - 1, first_usable, last_usable, &disk_guid, 2, entries_crc);
    let backup_entries_lba = sectors - 33;
    let bak = gpt_header(sectors - 1, 1, first_usable, last_usable, &disk_guid, backup_entries_lba, entries_crc);

    let mut f = OpenOptions::new()
        .read(true)
        .write(true)
        .open(dev)
        .map_err(|e| format!("открытие {}: {}", dev, e))?;
    let zeros = vec![0u8; 1024 * 1024];
    f.write_all(&zeros).map_err(|e| format!("очистка диска: {}", e))?;
    f.seek(SeekFrom::Start(0)).map_err(|e| e.to_string())?;
    f.write_all(&mbr).map_err(|e| format!("запись MBR: {}", e))?;
    f.write_all(&pri).map_err(|e| format!("запись GPT: {}", e))?;
    f.write_all(&entries).map_err(|e| format!("запись таблицы разделов: {}", e))?;
    let end_off = sectors * 512;
    f.seek(SeekFrom::Start(end_off - 1024 * 1024)).map_err(|e| e.to_string())?;
    f.write_all(&zeros).map_err(|e| format!("очистка конца диска: {}", e))?;
    f.seek(SeekFrom::Start(backup_entries_lba * 512)).map_err(|e| e.to_string())?;
    f.write_all(&entries).map_err(|e| format!("запись резервной таблицы разделов: {}", e))?;
    f.seek(SeekFrom::Start((sectors - 1) * 512)).map_err(|e| e.to_string())?;
    f.write_all(&bak).map_err(|e| format!("запись резервного GPT: {}", e))?;
    let _ = f.sync_all();
    drop(f);

    let fd_file = File::open(dev).map_err(|e| e.to_string())?;
    {
        use std::os::unix::io::AsRawFd;
        unsafe {
            libc::ioctl(fd_file.as_raw_fd(), 0x125f /* BLKRRPART */, 0);
        }
    }
    let t0 = Instant::now();
    while (!Path::new(esp_part).exists() || !Path::new(root_part).exists())
        && t0.elapsed() < Duration::from_secs(5)
    {
        std::thread::sleep(Duration::from_millis(100));
    }
    if !Path::new(esp_part).exists() || !Path::new(root_part).exists() {
        return Err(format!(
            "разделы {} и {} не появились после разметки",
            esp_part, root_part
        ));
    }
    Ok(())
}

fn busybox(args: &[&str]) -> Result<std::process::Output, String> {
    Command::new("/bin/busybox")
        .args(args)
        .output()
        .map_err(|e| format!("busybox {}: {}", args.join(" "), e))
}

fn write_mbr(dev: &str, part: &str) -> Result<(), String> {
    let name = dev.rsplit('/').next().unwrap_or(dev);
    let sectors: u64 = fs::read_to_string(format!("/sys/block/{}/size", name))
        .map_err(|e| format!("не удалось узнать размер диска: {}", e))?
        .trim()
        .parse()
        .map_err(|e| format!("размер диска: {}", e))?;
    if sectors < 4096 {
        return Err("диск слишком мал для установки".to_string());
    }
    let start: u64 = 2048;
    let count = (sectors - start).min(u32::MAX as u64) as u32;
    let mut mbr = vec![0u8; 512];
    if let Ok(b) = fs::read("/usr/share/syslinux/mbr.bin") {
        let n = b.len().min(440);
        mbr[..n].copy_from_slice(&b[..n]);
    }
    // одна активная партиция Linux (0x83) с LBA 2048 до конца диска
    let e = &mut mbr[446..462];
    e[0] = 0x80;
    e[1] = 0xFE;
    e[2] = 0xFF;
    e[3] = 0xFF;
    e[4] = 0x83;
    e[5] = 0xFE;
    e[6] = 0xFF;
    e[7] = 0xFF;
    e[8..12].copy_from_slice(&(start as u32).to_le_bytes());
    e[12..16].copy_from_slice(&count.to_le_bytes());
    mbr[510] = 0x55;
    mbr[511] = 0xAA;

    let mut f = OpenOptions::new()
        .write(true)
        .open(dev)
        .map_err(|e| format!("открытие {}: {}", dev, e))?;
    let zeros = vec![0u8; 1024 * 1024];
    f.write_all(&zeros).map_err(|e| format!("очистка диска: {}", e))?;
    f.seek(SeekFrom::Start(0)).map_err(|e| e.to_string())?;
    f.write_all(&mbr).map_err(|e| format!("запись MBR: {}", e))?;
    let _ = f.sync_all();

    let fd_file = File::open(dev).map_err(|e| e.to_string())?;
    {
        use std::os::unix::io::AsRawFd;
        unsafe {
            libc::ioctl(fd_file.as_raw_fd(), 0x125f /* BLKRRPART */, 0);
        }
    }
    let t0 = Instant::now();
    while !Path::new(part).exists() && t0.elapsed() < Duration::from_secs(5) {
        std::thread::sleep(Duration::from_millis(100));
    }
    if !Path::new(part).exists() {
        return Err(format!("раздел {} не появился после разметки", part));
    }
    Ok(())
}

fn copy_tree(
    src: &Path,
    dst: &Path,
    copied: &mut u64,
    total: u64,
    tx: &mpsc::Sender<Msg>,
    last: &mut Instant,
) -> Result<(), String> {
    let meta = fs::symlink_metadata(src).map_err(|e| format!("{}: {}", src.display(), e))?;
    let ft = meta.file_type();
    if ft.is_symlink() {
        if let Some(parent) = dst.parent() {
            let _ = fs::create_dir_all(parent);
        }
        let target = fs::read_link(src).map_err(|e| format!("симлинк {}: {}", src.display(), e))?;
        let _ = fs::remove_file(dst);
        symlink(&target, dst).map_err(|e| format!("симлинк {}: {}", dst.display(), e))?;
    } else if ft.is_dir() {
        fs::create_dir_all(dst).map_err(|e| format!("каталог {}: {}", dst.display(), e))?;
        for e in fs::read_dir(src)
            .map_err(|e| format!("каталог {}: {}", src.display(), e))?
            .flatten()
        {
            copy_tree(&e.path(), &dst.join(e.file_name()), copied, total, tx, last)?;
        }
        let _ = fs::set_permissions(dst, fs::Permissions::from_mode(meta.permissions().mode() & 0o7777));
    } else if ft.is_file() {
        if let Some(parent) = dst.parent() {
            let _ = fs::create_dir_all(parent);
        }
        fs::copy(src, dst).map_err(|e| format!("копирование {}: {}", src.display(), e))?;
        let _ = fs::set_permissions(dst, fs::Permissions::from_mode(meta.permissions().mode() & 0o7777));
        *copied += meta.len();
        if last.elapsed() >= Duration::from_millis(250) {
            *last = Instant::now();
            let frac = if total > 0 {
                (*copied as f64 / total as f64).clamp(0.0, 1.0)
            } else {
                0.0
            };
            let pct = 20.0 + (frac as f32) * 60.0;
            let _ = tx.send(Msg::Progress(
                pct,
                format!("Копирование системы… {}%", pct as i32),
            ));
        }
    }
    Ok(())
}

fn dir_size(p: &Path) -> u64 {
    let mut sum = 0u64;
    if let Ok(meta) = fs::symlink_metadata(p) {
        if meta.file_type().is_symlink() {
            return 0;
        }
        if meta.is_file() {
            return meta.len();
        }
        if meta.is_dir() {
            if let Ok(rd) = fs::read_dir(p) {
                for e in rd.flatten() {
                    sum += dir_size(&e.path());
                }
            }
        }
    }
    sum
}

fn run_install(dev: &str, uefi: bool, tx: &mpsc::Sender<Msg>) -> Result<(), String> {
    let name = dev
        .strip_prefix("/dev/")
        .ok_or_else(|| format!("некорректное имя диска: {}", dev))?
        .to_string();
    let _ = tx.send(Msg::Progress(2.0, "Подготовка диска…".to_string()));

    // отмонтируем всё, что смонтировано с этого диска
    if let Ok(mounts) = fs::read_to_string("/proc/mounts") {
        for line in mounts.lines() {
            let src = line.split_whitespace().next().unwrap_or("");
            if src.starts_with(&format!("/dev/{}", name)) {
                if let Some(mp) = line.split_whitespace().nth(1) {
                    let _ = busybox(&["umount", "-l", mp]);
                }
            }
        }
    }

    if uefi {
        return run_install_uefi(dev, tx);
    }

    let part = part_num(dev, 1);
    let _ = tx.send(Msg::Progress(5.0, "Создание таблицы разделов (MBR)…".to_string()));
    write_mbr(dev, &part)?;

    let _ = tx.send(Msg::Progress(10.0, "Форматирование раздела в ext4…".to_string()));
    // ^64bit: загрузчик syslinux 6.04 умеет читать только 32-байтные дескрипторы
    // групп ext4, а по умолчанию mke2fs создаёт 64-битную ФС.
    let out = Command::new("/sbin/mkfs.ext4")
        .args(["-F", "-O", "^64bit", "-L", "LUMEN_ROOT", &part])
        .output()
        .map_err(|e| format!("mkfs.ext4: {}", e))?;
    if !out.status.success() {
        let err = String::from_utf8_lossy(&out.stderr).trim().to_string();
        return Err(format!("ошибка форматирования: {}", err));
    }

    let _ = tx.send(Msg::Progress(18.0, "Монтирование раздела…".to_string()));
    let target = "/mnt/install-root";
    let _ = fs::create_dir_all(target);
    let out = busybox(&["mount", "-t", "ext4", &part, target])?;
    if !out.status.success() {
        return Err(format!(
            "не удалось смонтировать {}: {}",
            part,
            String::from_utf8_lossy(&out.stderr).trim()
        ));
    }

    let res = install_to_target(dev, &part, target, tx);
    // в любом случае пытаемся размонтировать
    let _ = busybox(&["umount", target]);
    let _ = busybox(&["umount", "-l", target]);
    res
}

fn run_install_uefi(dev: &str, tx: &mpsc::Sender<Msg>) -> Result<(), String> {
    let esp_part = part_num(dev, 1);
    let root_part = part_num(dev, 2);
    let _ = tx.send(Msg::Progress(5.0, "Создание таблицы разделов (GPT)…".to_string()));
    write_gpt(dev, &esp_part, &root_part)?;

    let _ = tx.send(Msg::Progress(9.0, "Форматирование EFI-раздела (FAT32)…".to_string()));
    let mkfat = if Path::new("/sbin/mkfs.fat").exists() {
        "/sbin/mkfs.fat"
    } else {
        "/usr/sbin/mkfs.fat"
    };
    let out = Command::new(mkfat)
        .args(["-F", "32", "-n", "LUMEN_ESP", &esp_part])
        .output()
        .map_err(|e| format!("mkfs.fat: {}", e))?;
    if !out.status.success() {
        return Err(format!(
            "ошибка форматирования EFI-раздела: {} {}",
            String::from_utf8_lossy(&out.stdout).trim(),
            String::from_utf8_lossy(&out.stderr).trim()
        ));
    }

    let _ = tx.send(Msg::Progress(12.0, "Форматирование раздела системы в ext4…".to_string()));
    let out = Command::new("/sbin/mkfs.ext4")
        .args(["-F", "-L", "LUMEN_ROOT", &root_part])
        .output()
        .map_err(|e| format!("mkfs.ext4: {}", e))?;
    if !out.status.success() {
        let err = String::from_utf8_lossy(&out.stderr).trim().to_string();
        return Err(format!("ошибка форматирования: {}", err));
    }

    let _ = tx.send(Msg::Progress(16.0, "Монтирование разделов…".to_string()));
    let target = "/mnt/install-root";
    let esp_target = "/mnt/install-esp";
    let _ = fs::create_dir_all(target);
    let _ = fs::create_dir_all(esp_target);
    let out = busybox(&["mount", "-t", "ext4", &root_part, target])?;
    if !out.status.success() {
        return Err(format!(
            "не удалось смонтировать {}: {}",
            root_part,
            String::from_utf8_lossy(&out.stderr).trim()
        ));
    }
    let out = busybox(&["mount", "-t", "vfat", &esp_part, esp_target])?;
    if !out.status.success() {
        let _ = busybox(&["umount", target]);
        return Err(format!(
            "не удалось смонтировать {}: {}",
            esp_part,
            String::from_utf8_lossy(&out.stderr).trim()
        ));
    }

    let res = install_to_target_uefi(dev, &root_part, target, esp_target, tx);
    let _ = busybox(&["sync"]);
    let _ = busybox(&["umount", esp_target]);
    let _ = busybox(&["umount", target]);
    let _ = busybox(&["umount", "-l", esp_target]);
    let _ = busybox(&["umount", "-l", target]);
    res
}

fn copy_system(target: &str, tx: &mpsc::Sender<Msg>) -> Result<(), String> {
    // --- копирование rootfs ---
    let _ = tx.send(Msg::Progress(20.0, "Копирование системы… 0%".to_string()));
    let skip = [
        "proc", "sys", "dev", "tmp", "run", "mnt", "media", "lost+found", "boot",
    ];
    let mut total = 0u64;
    let mut tops: Vec<(String, std::path::PathBuf)> = Vec::new();
    let rd = fs::read_dir("/").map_err(|e| format!("чтение /: {}", e))?;
    for e in rd.flatten() {
        let nm = e.file_name().to_string_lossy().to_string();
        if skip.contains(&nm.as_str()) {
            continue;
        }
        let p = e.path();
        total += dir_size(&p);
        tops.push((nm, p));
    }
    tops.sort_by(|a, b| a.0.cmp(&b.0));
    let dst_root = Path::new(target);
    let mut copied = 0u64;
    let mut last = Instant::now();
    for (_nm, p) in tops {
        let dst = dst_root.join(p.file_name().unwrap_or_default());
        copy_tree(&p, &dst, &mut copied, total, tx, &mut last)?;
    }
    // обязательные каталоги установленной системы (их не копируем из live-rootfs)
    for d in ["proc", "sys", "dev", "tmp", "run", "mnt", "media"] {
        fs::create_dir_all(dst_root.join(d)).map_err(|e| format!("каталог /{}: {}", d, e))?;
    }
    let _ = fs::set_permissions(dst_root.join("tmp"), fs::Permissions::from_mode(0o1777));
    Ok(())
}

fn install_to_target(
    dev: &str,
    part: &str,
    target: &str,
    tx: &mpsc::Sender<Msg>,
) -> Result<(), String> {
    // /boot создаём до копирования системы, чтобы его inode и файлы загрузчика
    // попали в начало диска (первые группы ext4), куда гарантированно достаёт syslinux.
    let boot = Path::new(target).join("boot");
    fs::create_dir_all(&boot).map_err(|e| format!("создание /boot: {}", e))?;

    copy_system(target, tx)?;

    // --- загрузочные файлы ---
    let _ = tx.send(Msg::Progress(82.0, "Установка загрузчика…".to_string()));
    fs::create_dir_all(&boot).map_err(|e| format!("создание /boot: {}", e))?;
    for (src, dst_name) in [
        ("/usr/share/lumen/install/vmlinuz", "vmlinuz"),
        ("/usr/share/lumen/install/initrd-disk.cpio.gz", "initrd-disk.cpio.gz"),
        ("/usr/share/syslinux/ldlinux.c32", "ldlinux.c32"),
    ] {
        let sp = Path::new(src);
        if !sp.exists() {
            return Err(format!("не найден файл загрузки {}", src));
        }
        let dp = boot.join(dst_name);
        fs::copy(sp, &dp).map_err(|e| format!("копирование {}: {}", src, e))?;
        let _ = fs::set_permissions(&dp, fs::Permissions::from_mode(0o644));
    }
    let conf = format!(
        "DEFAULT lumen\nPROMPT 0\nTIMEOUT 10\nLABEL lumen\n  KERNEL /boot/vmlinuz\n  INITRD /boot/initrd-disk.cpio.gz\n  APPEND root={} rw console=tty0 console=ttyS0 loglevel=3 quiet fbcon=nodefer vt.global_cursor_default=0\n",
        part
    );
    fs::write(boot.join("extlinux.conf"), conf.as_bytes()).map_err(|e| format!("extlinux.conf: {}", e))?;
    // для совместимости со старыми syslinux
    fs::write(boot.join("syslinux.cfg"), conf.as_bytes()).map_err(|e| format!("syslinux.cfg: {}", e))?;

    let out = Command::new("/sbin/extlinux")
        .args(["--install", "/mnt/install-root/boot"])
        .output()
        .map_err(|e| format!("extlinux: {}", e))?;
    if !out.status.success() {
        let err = String::from_utf8_lossy(&out.stderr).trim().to_string();
        let o = String::from_utf8_lossy(&out.stdout).trim().to_string();
        return Err(format!("extlinux не установлен: {} {}", err, o));
    }

    let _ = tx.send(Msg::Progress(95.0, "Завершение…".to_string()));
    let _ = busybox(&["sync"]);
    let _ = dev;
    Ok(())
}

fn install_to_target_uefi(
    dev: &str,
    root_part: &str,
    target: &str,
    esp_target: &str,
    tx: &mpsc::Sender<Msg>,
) -> Result<(), String> {
    copy_system(target, tx)?;

    let _ = tx.send(Msg::Progress(82.0, "Установка UEFI-загрузчика (GRUB)…".to_string()));
    let esp = Path::new(esp_target);
    let efi_dir = esp.join("EFI").join("BOOT");
    let boot_dir = esp.join("boot");
    let grub_dir = boot_dir.join("grub");
    for d in [efi_dir.clone(), boot_dir.clone(), grub_dir.clone()] {
        fs::create_dir_all(&d).map_err(|e| format!("каталог {}: {}", d.display(), e))?;
    }
    for (src, dst) in [
        ("/usr/share/lumen/install/BOOTX64-esp.efi", efi_dir.join("BOOTX64.EFI")),
        ("/usr/share/lumen/install/vmlinuz", boot_dir.join("vmlinuz")),
        ("/usr/share/lumen/install/initrd-disk.cpio.gz", boot_dir.join("initrd-disk.cpio.gz")),
    ] {
        if !Path::new(src).exists() {
            return Err(format!("не найден файл загрузки {}", src));
        }
        fs::copy(src, &dst).map_err(|e| format!("копирование {}: {}", src, e))?;
    }
    let conf = format!(
        "set timeout=0\nset default=0\nmenuentry \"Lumen OS\" {{\n  linux /boot/vmlinuz root={} rw console=tty0 console=ttyS0 loglevel=3 quiet fbcon=nodefer vt.global_cursor_default=0\n  initrd /boot/initrd-disk.cpio.gz\n}}\n",
        root_part
    );
    fs::write(grub_dir.join("grub.cfg"), conf.as_bytes()).map_err(|e| format!("grub.cfg: {}", e))?;

    let _ = tx.send(Msg::Progress(95.0, "Завершение…".to_string()));
    let _ = busybox(&["sync"]);
    let _ = dev;
    Ok(())
}
