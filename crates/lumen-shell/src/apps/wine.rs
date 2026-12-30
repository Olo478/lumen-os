//! Запуск Windows-программ через встроенный Wine 10.19 на виртуальном
//! X-сервере Xvfb. Кадр Xvfb читается из файла (-fbdir), ввод передаётся
//! через расширение XTEST минимальным собственным X11-клиентом (без Xlib).

use std::fs::{self, File};
use std::io::{Read, Write};
use std::os::unix::net::UnixStream;
use std::path::Path;
use std::process::{Child, Command, Stdio};
use std::sync::{Mutex, OnceLock};
use std::time::{Duration, Instant};

use lumen_ui::{Canvas, Rect};

use crate::fonts::Fonts;
use crate::theme::*;
use crate::ui;

const DISPLAY: &str = ":99";
const FB_PATH: &str = "/tmp/xvfb/Xvfb_screen0";
const X11_SOCK: &str = "/tmp/.X11-unix/X99";
const XVFB_W: usize = 800;
const XVFB_H: usize = 600;

static XVFB: OnceLock<Mutex<Option<Child>>> = OnceLock::new();

fn log_tail_lines(path: &str, max_lines: usize) -> Vec<String> {
    match fs::read_to_string(path) {
        Ok(s) => {
            let all: Vec<&str> = s.lines().filter(|l| !l.trim().is_empty()).collect();
            let start = all.len().saturating_sub(max_lines);
            all[start..].iter().map(|s| s.to_string()).collect()
        }
        Err(_) => Vec::new(),
    }
}

/// Запускает Xvfb :99 с файловым framebuffer (-fbdir /tmp/xvfb), если его ещё нет.
pub fn ensure_xvfb() -> Result<(), String> {
    if Path::new(X11_SOCK).exists() && Path::new(FB_PATH).exists() {
        return Ok(());
    }
    let lock = XVFB.get_or_init(|| Mutex::new(None));
    let mut guard = lock.lock().map_err(|_| "Xvfb mutex poisoned".to_string())?;
    if Path::new(X11_SOCK).exists() && Path::new(FB_PATH).exists() {
        return Ok(());
    }
    let _ = fs::create_dir_all("/tmp/xvfb");
    let _ = fs::remove_file("/tmp/xvfb/Xvfb_screen0");
    let log_path = "/tmp/xvfb.log";
    let logf = File::create(log_path).map_err(|e| format!("лог Xvfb: {}", e))?;
    let log2 = logf.try_clone().map_err(|e| format!("лог Xvfb: {}", e))?;
    let child = Command::new("/usr/bin/Xvfb")
        .args([
            DISPLAY,
            "-screen",
            "0",
            "800x600x24",
            "-fbdir",
            "/tmp/xvfb",
            "-nolisten",
            "tcp",
            "-ac",
            "-noreset",
        ])
        .env("PATH", "/usr/local/bin:/usr/bin:/bin")
        .env("HOME", "/root")
        .stdin(Stdio::null())
        .stdout(Stdio::from(logf))
        .stderr(Stdio::from(log2))
        .spawn()
        .map_err(|e| format!("запуск Xvfb: {}", e))?;
    *guard = Some(child);
    let start = Instant::now();
    loop {
        if Path::new(X11_SOCK).exists() && Path::new(FB_PATH).exists() {
            std::thread::sleep(Duration::from_millis(150));
            return Ok(());
        }
        if let Some(ch) = guard.as_mut() {
            if let Ok(Some(st)) = ch.try_wait() {
                let tail = log_tail_lines(log_path, 6).join(" | ");
                return Err(format!("Xvfb завершился ({}): {}", st, tail));
            }
        }
        if start.elapsed() > Duration::from_secs(8) {
            let tail = log_tail_lines(log_path, 6).join(" | ");
            return Err(format!("Xvfb не запустился за 8 с: {}", tail));
        }
        std::thread::sleep(Duration::from_millis(60));
    }
}

// ---------------------------------------------------------------- X11/XTest --

/// Минимальный X11-клиент: подключение, XTEST FakeInput (движение, кнопки, клавиши).
pub struct X11 {
    stream: UnixStream,
    root: u32,
    xtest: u8,
}

impl X11 {
    pub fn connect() -> Result<X11, String> {
        let mut stream = UnixStream::connect(X11_SOCK)
            .map_err(|e| format!("подключение к Xvfb ({}): {}", X11_SOCK, e))?;
        stream
            .set_read_timeout(Some(Duration::from_secs(4)))
            .map_err(|e| e.to_string())?;
        stream
            .set_write_timeout(Some(Duration::from_secs(2)))
            .map_err(|e| e.to_string())?;
        // Connection Setup: byte order 'l', protocol 11.0, без авторизации.
        let setup_req: [u8; 12] = [0x6c, 0, 11, 0, 0, 0, 0, 0, 0, 0, 0, 0];
        stream
            .write_all(&setup_req)
            .map_err(|e| format!("X11 setup write: {}", e))?;
        let mut hdr = [0u8; 8];
        stream
            .read_exact(&mut hdr)
            .map_err(|e| format!("X11 setup read: {}", e))?;
        if hdr[0] != 1 {
            let n = u16::from_le_bytes([hdr[6], hdr[7]]) as usize * 4;
            let mut reason = vec![0u8; n.min(1024)];
            let _ = stream.read_exact(&mut reason);
            return Err(format!(
                "X11 setup failed (status {}): {}",
                hdr[0],
                String::from_utf8_lossy(&reason).trim()
            ));
        }
        let add_len = u16::from_le_bytes([hdr[6], hdr[7]]) as usize * 4;
        let mut setup = vec![0u8; add_len];
        stream
            .read_exact(&mut setup)
            .map_err(|e| format!("X11 setup data: {}", e))?;
        if setup.len() < 32 {
            return Err("X11 setup слишком короткий".to_string());
        }
        let vendor_len = u16::from_le_bytes([setup[16], setup[17]]) as usize;
        let num_formats = setup[21] as usize;
        let off = 32 + ((vendor_len + 3) & !3) + num_formats * 8;
        if off + 4 > setup.len() {
            return Err("X11 setup: нет описания экрана".to_string());
        }
        let root = u32::from_le_bytes([setup[off], setup[off + 1], setup[off + 2], setup[off + 3]]);

        // QueryExtension("XTEST") — opcode 98.
        let name = b"XTEST";
        let mut req = Vec::with_capacity(16);
        let padded = (name.len() + 3) & !3;
        let len_units = ((8 + padded) / 4) as u16;
        req.push(98u8);
        req.push(0u8);
        req.extend_from_slice(&len_units.to_le_bytes());
        req.extend_from_slice(&(name.len() as u16).to_le_bytes());
        req.extend_from_slice(&0u16.to_le_bytes());
        req.extend_from_slice(name);
        req.extend_from_slice(&vec![0u8; padded - name.len()]);
        stream
            .write_all(&req)
            .map_err(|e| format!("X11 QueryExtension: {}", e))?;
        let mut reply = [0u8; 32];
        stream
            .read_exact(&mut reply)
            .map_err(|e| format!("X11 QueryExtension reply: {}", e))?;
        if reply[8] == 0 {
            return Err("в Xvfb нет расширения XTEST".to_string());
        }
        let xtest = reply[9];
        Ok(X11 { stream, root, xtest })
    }

    fn fake(&mut self, typ: u8, detail: u8, x: i16, y: i16) -> Result<(), String> {
        let mut b = [0u8; 36];
        b[0] = self.xtest;
        b[1] = 2; // X_XTestFakeInput
        b[2..4].copy_from_slice(&9u16.to_le_bytes());
        b[4] = typ;
        b[5] = detail;
        // time = 0 (CurrentTime) — байты 8..12
        b[12..16].copy_from_slice(&self.root.to_le_bytes());
        b[24..26].copy_from_slice(&x.to_le_bytes());
        b[26..28].copy_from_slice(&y.to_le_bytes());
        self.stream
            .write_all(&b)
            .map_err(|e| format!("XTest write: {}", e))
    }

    pub fn motion(&mut self, x: i32, y: i32) {
        let x = x.clamp(0, XVFB_W as i32 - 1) as i16;
        let y = y.clamp(0, XVFB_H as i32 - 1) as i16;
        let _ = self.fake(6, 0, x, y); // MotionNotify, absolute
    }

    pub fn button(&mut self, btn: u32, press: bool) {
        let _ = self.fake(if press { 4 } else { 5 }, btn as u8, 0, 0);
    }

    pub fn key(&mut self, keycode: u8, press: bool) {
        let _ = self.fake(if press { 2 } else { 3 }, keycode, 0, 0);
    }
}

// ------------------------------------------------------- Xvfb framebuffer ----

/// Разобранный заголовок XWD-файла Xvfb и фактическое смещение пикселей.
struct Xwd {
    w: usize,
    h: usize,
    bpl: usize,
    off: usize,
    be: bool,
}

fn parse_xwd(data: &[u8]) -> Result<Xwd, String> {
    if data.len() < 100 {
        return Err("framebuffer Xvfb ещё не готов".to_string());
    }
    let be32 = |o: usize| -> u32 {
        u32::from_be_bytes([data[o], data[o + 1], data[o + 2], data[o + 3]])
    };
    let header_size = be32(0) as usize;
    let w = be32(16) as usize;
    let h = be32(20) as usize;
    let byte_order = be32(28);
    let bpp = be32(44) as usize;
    let bpl = be32(48) as usize;
    let ncolors = be32(76) as usize;
    if w == 0 || h == 0 || w > 4096 || h > 4096 || bpp != 32 {
        return Err(format!("Xvfb fb: формат {}x{}x{} не поддерживается", w, h, bpp));
    }
    if bpl < w * 4 {
        return Err(format!("Xvfb fb: bytes_per_line {} < {}", bpl, w * 4));
    }
    let need = bpl.checked_mul(h).ok_or_else(|| "fb overflow".to_string())?;
    if need > data.len() {
        return Err("framebuffer Xvfb не готов".to_string());
    }
    // Xvfb кладёт за XWD-заголовком ровно bpl*h байт пикселей (файл
    // заканчивается ими), но поле header_size в его заголовке не совпадает
    // с реальным началом данных — отсчитываем пиксели от конца файла.
    let tail_off = data.len() - need;
    let off = if tail_off >= 100 {
        tail_off
    } else {
        [header_size, header_size + ncolors * 12]
            .into_iter()
            .find(|o| o.checked_add(need).map(|e| e <= data.len()).unwrap_or(false))
            .ok_or_else(|| "framebuffer Xvfb не готов".to_string())?
    };
    Ok(Xwd {
        w,
        h,
        bpl,
        off,
        be: byte_order != 0,
    })
}

fn xwd_pixels(data: &[u8], x: &Xwd) -> Vec<u32> {
    let mut out = vec![0u32; x.w * x.h];
    for y in 0..x.h {
        let row = &data[x.off + y * x.bpl..x.off + y * x.bpl + x.w * 4];
        let dst = &mut out[y * x.w..(y + 1) * x.w];
        for (px_out, p) in dst.iter_mut().zip(row.chunks_exact(4)) {
            let v = if x.be {
                u32::from_be_bytes([p[0], p[1], p[2], p[3]])
            } else {
                u32::from_le_bytes([p[0], p[1], p[2], p[3]])
            };
            *px_out = v & 0x00FF_FFFF;
        }
    }
    out
}

/// Быстрый хеш сырых пикселей (8-байтовые куски), без конвертации всего кадра.
fn xwd_hash(data: &[u8], x: &Xwd) -> u64 {
    let row_bytes = x.w * 4;
    let mut h: u64 = 0xcbf29ce484222325;
    for y in 0..x.h {
        let row = &data[x.off + y * x.bpl..x.off + y * x.bpl + row_bytes];
        let mut chunks = row.chunks_exact(8);
        for c in &mut chunks {
            let v = u64::from_le_bytes([c[0], c[1], c[2], c[3], c[4], c[5], c[6], c[7]]);
            h ^= v;
            h = h.wrapping_mul(0x100000001b3);
        }
        for &b in chunks.remainder() {
            h ^= b as u64;
            h = h.wrapping_mul(0x100000001b3);
        }
    }
    h
}

fn read_xwd_frame(path: &str) -> Result<(Xwd, u64, Vec<u32>), String> {
    let data = fs::read(path).map_err(|e| format!("framebuffer Xvfb: {}", e))?;
    let x = parse_xwd(&data)?;
    let hash = xwd_hash(&data, &x);
    let px = xwd_pixels(&data, &x);
    Ok((x, hash, px))
}

fn sanitize_name(s: &str) -> String {
    s.chars()
        .map(|c| {
            if c.is_ascii_alphanumeric() || c == '-' || c == '_' || c == '.' {
                c
            } else {
                '_'
            }
        })
        .collect()
}

// ------------------------------------------------------------------- app -----

pub struct WineApp {
    pub exe: String,
    pub name: String,
    x11: Option<X11>,
    fb_w: usize,
    fb_h: usize,
    frame: Vec<u32>,
    have_frame: bool,
    child: Option<Child>,
    pub exited: bool,
    status: String,
    log_path: String,
    error: String,
    started: Instant,
    last_poll: Instant,
    last_hash: u64,
    last_motion: (i32, i32),
    /// Прямоугольник вывода Xvfb на экране (x, y, w, h) в координатах холста.
    last_dst: (i32, i32, i32, i32),
}

impl WineApp {
    pub fn launch(exe: &str) -> WineApp {
        let name = Path::new(exe)
            .file_name()
            .map(|s| s.to_string_lossy().to_string())
            .unwrap_or_else(|| "app.exe".to_string());
        let _ = fs::create_dir_all("/usr/lumen/cap");
        let log_path = format!("/usr/lumen/cap/wine-{}.log", sanitize_name(&name));
        let mut app = WineApp {
            exe: exe.to_string(),
            name: name.clone(),
            x11: None,
            fb_w: 0,
            fb_h: 0,
            frame: Vec::new(),
            have_frame: false,
            child: None,
            exited: false,
            status: "запуск...".to_string(),
            log_path: log_path.clone(),
            error: String::new(),
            started: Instant::now(),
            last_poll: Instant::now(),
            last_hash: 0,
            last_motion: (-1, -1),
            last_dst: (0, 0, 0, 0),
        };
        if let Err(e) = ensure_xvfb() {
            app.error = e;
            return app;
        }
        match X11::connect() {
            Ok(x) => app.x11 = Some(x),
            Err(e) => {
                app.error = e;
                return app;
            }
        }
        match read_xwd_frame(FB_PATH) {
            Ok((x, hash, px)) => {
                app.fb_w = x.w;
                app.fb_h = x.h;
                app.frame = px;
                app.have_frame = true;
                app.last_hash = hash;
            }
            Err(e) => {
                app.error = e;
                return app;
            }
        }
        let logf = match File::create(&log_path) {
            Ok(f) => f,
            Err(e) => {
                app.error = format!("лог Wine {}: {}", log_path, e);
                return app;
            }
        };
        let log2 = match logf.try_clone() {
            Ok(f) => f,
            Err(e) => {
                app.error = format!("лог Wine: {}", e);
                return app;
            }
        };
        let child = Command::new("/usr/bin/wine64")
            .arg("explorer")
            .arg("/desktop=Lumen,800x600")
            .arg(exe)
            .env("DISPLAY", DISPLAY)
            .env("WINEPREFIX", "/home/user/.wine")
            .env("WINEDEBUG", "-all")
            .env("WINEDLLOVERRIDES", "mscoree,mshtml=")
            .env("HOME", "/home/user")
            .env("USER", "user")
            .env("LOGNAME", "user")
            .env("PATH", "/usr/local/bin:/usr/bin:/bin:/usr/lib/jvm/java-17-openjdk/bin")
            .env("LANG", "C.UTF-8")
            .env("TMPDIR", "/tmp")
            .stdin(Stdio::null())
            .stdout(Stdio::from(logf))
            .stderr(Stdio::from(log2))
            .spawn();
        match child {
            Ok(ch) => {
                app.child = Some(ch);
                app.status = "Wine запускает приложение...".to_string();
                crate::klog(&format!("wine: {} запущен ({})", name, exe));
            }
            Err(e) => {
                app.error = format!("не удалось запустить Wine: {}", e);
            }
        }
        app
    }

    pub fn title(&self) -> String {
        format!("Wine — {}", self.name)
    }

    pub fn log_tail(&self, n: usize) -> Vec<String> {
        log_tail_lines(&self.log_path, n)
    }

    /// Опрос: изменился ли кадр Xvfb или завершился процесс.
    pub fn poll(&mut self) -> bool {
        let mut changed = false;
        if self.child.is_some() && !self.exited {
            if let Some(ch) = self.child.as_mut() {
                if let Ok(Some(st)) = ch.try_wait() {
                    self.exited = true;
                    self.status = format!("процесс завершён ({})", st);
                    self.child = None;
                    crate::klog(&format!("wine: {} — {}", self.name, self.status));
                    changed = true;
                }
            }
        }
        if self.fb_w == 0 || self.fb_h == 0 {
            return changed;
        }
        if self.last_poll.elapsed() < Duration::from_millis(45) {
            return changed;
        }
        self.last_poll = Instant::now();
        match fs::read(FB_PATH)
            .map_err(|e| format!("framebuffer Xvfb: {}", e))
            .and_then(|data| {
                let x = parse_xwd(&data)?;
                Ok((data, x))
            }) {
            Ok((data, x)) => {
                if x.w != self.fb_w || x.h != self.fb_h {
                    self.fb_w = x.w;
                    self.fb_h = x.h;
                }
                let hsh = xwd_hash(&data, &x);
                if hsh != self.last_hash || !self.have_frame {
                    self.last_hash = hsh;
                    self.frame = xwd_pixels(&data, &x);
                    self.have_frame = true;
                    changed = true;
                }
            }
            Err(e) => {
                if !self.have_frame && self.started.elapsed() > Duration::from_secs(6) && self.error.is_empty() {
                    self.error = e;
                }
            }
        }
        changed
    }

    /// Перевод координат курсора (экранных) в координаты Xvfb.
    pub fn x11_point(&self, x: i32, y: i32) -> Option<(i32, i32)> {
        let (dx0, dy0, dw, dh) = self.last_dst;
        if dw <= 0 || dh <= 0 || self.fb_w == 0 || self.fb_h == 0 {
            return None;
        }
        if x < dx0 || y < dy0 || x >= dx0 + dw || y >= dy0 + dh {
            return None;
        }
        let px = (x - dx0) as i64 * self.fb_w as i64 / dw as i64;
        let py = (y - dy0) as i64 * self.fb_h as i64 / dh as i64;
        Some((px as i32, py as i32))
    }

    pub fn motion(&mut self, x: i32, y: i32) {
        if self.last_motion == (x, y) {
            return;
        }
        self.last_motion = (x, y);
        if let Some(x11) = &mut self.x11 {
            x11.motion(x, y);
        }
    }

    pub fn button(&mut self, btn: u32, press: bool) {
        if let Some(x11) = &mut self.x11 {
            x11.button(btn, press);
        }
    }

    pub fn wheel(&mut self, delta: i32, xy: (i32, i32)) {
        self.motion(xy.0, xy.1);
        let btn = if delta > 0 { 4 } else { 5 };
        let n = delta.abs().min(10);
        if let Some(x11) = &mut self.x11 {
            for _ in 0..n {
                x11.button(btn, true);
                x11.button(btn, false);
            }
        }
    }

    pub fn key(&mut self, code: u16, value: i32) {
        if value == 2 {
            return;
        }
        if let Some(x11) = &mut self.x11 {
            let kc = ((code as u32) + 8).min(255) as u8;
            x11.key(kc, value != 0);
        }
    }

    pub fn draw(&mut self, c: &mut Canvas, fonts: &Fonts, area: Rect, _mouse: Option<(i32, i32)>) {
        if area.w < 240 || area.h < 160 {
            return;
        }
        let status_h = 24;
        let view = Rect::new(area.x, area.y, area.w, area.h - status_h);
        c.fill_rect_clip(view.x, view.y, view.w, view.h, 0x05070D, view);
        if !self.error.is_empty() && !self.have_frame {
            fonts
                .f17b
                .draw_clip(c, view.x + 18, view.y + 16, "Wine не запустился", DANGER, Some(view));
            let mut y = view.y + 48;
            let mut lines: Vec<String> = self.error.lines().map(|s| s.to_string()).collect();
            lines.extend(self.log_tail(10));
            for line in lines {
                if y + 18 > view.bottom() - 8 {
                    break;
                }
                let shown = ui::fit_text(&fonts.f13, &line, view.w - 36);
                fonts
                    .f13
                    .draw_clip(c, view.x + 18, y, &shown, TEXT_DIM, Some(view));
                y += 18;
            }
        } else {
            let fw = self.fb_w.max(1) as i64;
            let fh = self.fb_h.max(1) as i64;
            let (dw, dh) = if (view.w as i64) * fh <= (view.h as i64) * fw {
                (view.w as i64, ((view.w as i64) * fh / fw).max(1))
            } else {
                (((view.h as i64) * fw / fh).max(1), view.h as i64)
            };
            let dw = dw as i32;
            let dh = dh as i32;
            let dx0 = view.x + (view.w - dw) / 2;
            let dy0 = view.y + (view.h - dh) / 2;
            self.last_dst = (dx0, dy0, dw, dh);
            if self.have_frame && !self.frame.is_empty() && dw > 0 && dh > 0 {
                let fw = self.fb_w;
                let fh = self.fb_h;
                for dy in 0..dh {
                    let sy = ((dy as usize) * fh) / (dh as usize);
                    let src_row = sy * fw;
                    let dst_row = ((dy0 + dy) as usize) * (c.w as usize);
                    for dx in 0..dw {
                        let sx = ((dx as usize) * fw) / (dw as usize);
                        let pxv = self.frame[src_row + sx];
                        let xx = dx0 + dx;
                        if xx >= 0 && xx < c.w {
                            c.px[dst_row + xx as usize] = pxv;
                        }
                    }
                }
            }
            if self.exited {
                let msg = format!("{} — {}", self.name, self.status);
                let clip = Rect::new(view.x + 20, view.y + view.h - 46, view.w - 40, 30);
                c.round_rect_a_clip(clip, 10.0, 0x0A1020, 0.88, view);
                let shown = ui::fit_text(&fonts.f13, &msg, clip.w - 24);
                fonts
                    .f13
                    .draw_clip(c, clip.x + 12, clip.y + 7, &shown, AMBER, Some(clip));
            }
        }
        let st = Rect::new(area.x, view.bottom(), area.w, status_h);
        c.fill_rect_clip(st.x, st.y, st.w, st.h, PANEL_DARK, area);
        c.fill_rect_clip(st.x, st.y, st.w, 1, BORDER_SOFT, area);
        let left = format!("Wine 10.19 · Xvfb :99 · {}×{}", self.fb_w, self.fb_h);
        fonts.f13.draw_clip(
            c,
            st.x + 10,
            st.y + (st.h - fonts.f13.line_height) / 2,
            &left,
            TEXT_DIM,
            Some(st),
        );
        let right = if self.exited {
            "завершено"
        } else if !self.error.is_empty() {
            "ошибка"
        } else {
            "работает"
        };
        fonts.f13.draw_right(
            c,
            st.right() - 10,
            st.y + (st.h - fonts.f13.line_height) / 2,
            right,
            if self.exited { AMBER } else if !self.error.is_empty() { DANGER } else { MINT },
            st,
        );
    }
}

impl Drop for WineApp {
    fn drop(&mut self) {
        // Закрыли окно Wine в оболочке — останавливаем процесс приложения,
        // иначе он продолжит работать на Xvfb :99 в фоне.
        if let Some(mut ch) = self.child.take() {
            let _ = ch.kill();
            let _ = ch.wait();
        }
        let _ = Command::new("/usr/bin/wineserver")
            .arg("-k")
            .env("WINEPREFIX", "/home/user/.wine")
            .env("HOME", "/home/user")
            .env("PATH", "/usr/local/bin:/usr/bin:/bin")
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .status();
    }
}
