//! lumen-shell — графическая оболочка Lumen OS.

mod apps;
mod clock;
mod desktop;
mod fonts;
mod icons;
mod keys;
mod loef;
mod theme;
mod timesync;
mod ui;
mod wallpaper;

use std::io::Write;
use std::time::{Duration, Instant};

use lumen_ui::{Framebuffer, Input, Rect};

pub fn klog(msg: &str) {
    if let Ok(mut f) = std::fs::OpenOptions::new()
        .write(true)
        .open("/dev/kmsg")
    {
        let _ = writeln!(f, "<6>lumen-shell: {}", msg);
    }
    let _ = writeln!(std::io::stderr(), "lumen-shell: {}", msg);
}

fn main() {
    let fb = loop {
        match Framebuffer::open() {
            Ok(f) => break f,
            Err(e) => {
                klog(&format!("framebuffer: {}", e));
                std::thread::sleep(Duration::from_millis(400));
            }
        }
    };
    klog(&format!("framebuffer {}x{}", fb.width, fb.height));

    let mut input = Input::open();
    let mut logged_kb = input.has_keyboard();
    let mut logged_mouse = input.has_mouse();
    let mut logged_mice = input.mouse_count();
    klog(&format!(
        "input devices: keyboard={} mouse={} mice={}",
        logged_kb, logged_mouse, logged_mice
    ));

    let mut desktop = desktop::Desktop::new(fb.width, fb.height);
    desktop.update_clock();
    desktop.draw();
    fb.present(&desktop.canvas.px);
    let mut prev: Vec<u32> = desktop.canvas.px.clone();
    klog("desktop ready");

    let mut last_clock = Instant::now();
    let mut last_blink = Instant::now();
    // Ограничитель полной перерисовки сцены: не чаще ~60 Гц (16 мс на кадр).
    // Курсор при этом обновляется отдельным быстрым путём, без перерисовки сцены.
    let frame_budget = Duration::from_micros(16_000);
    let mut last_draw = Instant::now();
    let mut pending_dirty = false;
    // Производительность: раз в 4 секунды пишем в лог FPS и время отрисовки.
    let mut perf_last = Instant::now();
    let mut perf_frames = 0u32;
    let mut perf_draw_ns = 0u128;
    let mut perf_present_ns = 0u128;
    let mut perf_cursor = 0u32;

    loop {
        // poll просыпается по вводу или по тикеру кадра (60 Гц).
        let events = input.poll(16);
        let kb_now = input.has_keyboard();
        let mouse_now = input.has_mouse();
        let mice_now = input.mouse_count();
        if kb_now != logged_kb || mouse_now != logged_mouse || mice_now != logged_mice {
            logged_kb = kb_now;
            logged_mouse = mouse_now;
            logged_mice = mice_now;
            klog(&format!(
                "input devices: keyboard={} mouse={} mice={}",
                kb_now, mouse_now, mice_now
            ));
        }
        let mut dirty = false;
        for ev in &events {
            if desktop.handle_event(ev) {
                dirty = true;
            }
        }
        // Запуск .LOEF (Lumen OS Executable File): программа работает напрямую
        // с /dev/fb0, пока оболочка ждёт её завершения.
        if let Some(path) = desktop.take_loef_pending() {
            match loef::run(&path) {
                Ok(()) => klog(&format!("loef: приложение завершено: {}", path)),
                Err(e) => {
                    klog(&format!("loef: ошибка запуска {}: {}", path, e));
                    desktop.show_error(format!("Не удалось запустить .LOEF\n{}\n\n{}", path, e));
                }
            }
            // Пока .LOEF-программа работала, в очередях evdev могли остаться её
            // события ввода: переоткрываем устройства и полностью перерисовываем стол.
            input = Input::open();
            desktop.draw();
            fb.present(&desktop.canvas.px);
            prev.copy_from_slice(&desktop.canvas.px);
            last_draw = Instant::now();
            pending_dirty = false;
        }
        if desktop.poll_apps() {
            dirty = true;
        }
        // Анимации: плавный курсор (только курсор) и док (нужна сцена).
        if desktop.animate() {
            dirty = true;
        }
        let now = Instant::now();
        if now.duration_since(last_clock).as_millis() >= 1000 {
            last_clock = now;
            desktop.update_clock();
            dirty = true;
        }
        if desktop.needs_blink() && now.duration_since(last_blink).as_millis() >= 530 {
            last_blink = now;
            desktop.blink_phase = !desktop.blink_phase;
            dirty = true;
        }
        if dirty {
            pending_dirty = true;
        }
        if pending_dirty && now.duration_since(last_draw) >= frame_budget {
            let t0 = Instant::now();
            desktop.draw();
            let t1 = Instant::now();
            present_diff(&fb, &desktop.canvas.px, &mut prev);
            let t2 = Instant::now();
            last_draw = t0;
            pending_dirty = false;
            perf_frames += 1;
            perf_draw_ns += (t1 - t0).as_nanos();
            perf_present_ns += (t2 - t1).as_nanos();
        } else if !pending_dirty && desktop.cursor_pending {
            let old = desktop.cursor_cell();
            desktop.redraw_cursor_only();
            let new = desktop.cursor_cell();
            if let Some(r) = union_rect(old, new) {
                present_region(&fb, &desktop.canvas.px, &mut prev, r);
            }
            perf_cursor += 1;
        }
        if now.duration_since(perf_last) >= Duration::from_secs(4) {
            if perf_frames > 0 || perf_cursor > 0 {
                let secs = now.duration_since(perf_last).as_secs_f32().max(0.001);
                let (avg_draw, avg_pres) = if perf_frames > 0 {
                    (
                        perf_draw_ns as f64 / 1e6 / perf_frames as f64,
                        perf_present_ns as f64 / 1e6 / perf_frames as f64,
                    )
                } else {
                    (0.0, 0.0)
                };
                klog(&format!(
                    "perf: fps={:.1} draw={:.1}ms present={:.1}ms cursor={}",
                    perf_frames as f32 / secs,
                    avg_draw,
                    avg_pres,
                    perf_cursor
                ));
            }
            perf_last = now;
            perf_frames = 0;
            perf_cursor = 0;
            perf_draw_ns = 0;
            perf_present_ns = 0;
        }
    }
}

fn union_rect(a: Option<Rect>, b: Option<Rect>) -> Option<Rect> {
    match (a, b) {
        (Some(a), Some(b)) => {
            let x0 = a.x.min(b.x);
            let y0 = a.y.min(b.y);
            let x1 = a.right().max(b.right());
            let y1 = a.bottom().max(b.bottom());
            Some(Rect::new(x0, y0, x1 - x0, y1 - y0))
        }
        (Some(a), None) => Some(a),
        (None, Some(b)) => Some(b),
        (None, None) => None,
    }
}

/// Быстрое обновление небольшой области (курсора): копируем только её строки
/// в видеопамять и синхронизируем prev-буфер.
fn present_region(fb: &Framebuffer, px: &[u32], prev: &mut [u32], r: Rect) {
    let x0 = r.x.max(0);
    let y0 = r.y.max(0);
    let x1 = r.right().min(fb.width);
    let y1 = r.bottom().min(fb.height);
    if x0 >= x1 || y0 >= y1 {
        return;
    }
    let w = fb.width as usize;
    let a = x0 as usize;
    let b = x1 as usize;
    for yy in y0..y1 {
        let off = yy as usize * w;
        prev[off + a..off + b].copy_from_slice(&px[off + a..off + b]);
    }
    fb.present_rect(px, x0, y0, x1 - x0, y1 - y0);
}

/// Копирует в видеопамять только изменившиеся строки/области кадра.
/// Это избавляет от полного копирования 4 МБ на каждый кадр (плавный курсор,
/// подсветка, часы) и убирает мерцание/рывки при работе в VMware.
fn present_diff(fb: &Framebuffer, px: &[u32], prev: &mut [u32]) {
    let w = fb.width as usize;
    let h = fb.height as usize;
    if px.len() < w * h || prev.len() < w * h {
        return;
    }
    let mut y = 0usize;
    while y < h {
        let start = y * w;
        if px[start..start + w] == prev[start..start + w] {
            y += 1;
            continue;
        }
        let y0 = y;
        let mut minx = w;
        let mut maxx = 0usize;
        while y < h {
            let s = y * w;
            let row = &px[s..s + w];
            let prow = &prev[s..s + w];
            if row == prow {
                break;
            }
            let mut x = 0usize;
            while x < w && row[x] == prow[x] {
                x += 1;
            }
            if x < minx {
                minx = x;
            }
            let mut xr = w;
            while xr > x && row[xr - 1] == prow[xr - 1] {
                xr -= 1;
            }
            if xr > maxx {
                maxx = xr;
            }
            y += 1;
        }
        if maxx > minx {
            fb.present_rect(px, minx as i32, y0 as i32, (maxx - minx) as i32, (y - y0) as i32);
            for yy in y0..y {
                let s = yy * w;
                prev[s..s + w].copy_from_slice(&px[s..s + w]);
            }
        }
    }
}

