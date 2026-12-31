//! Векторные пиктограммы, нарисованные примитивами lumen-ui.

use lumen_ui::Canvas;

use crate::theme::*;

pub fn fill_polygon(c: &mut Canvas, pts: &[(f32, f32)], color: u32) {
    if pts.len() < 3 {
        return;
    }
    let min_y = pts.iter().map(|p| p.1).fold(f32::INFINITY, f32::min).floor() as i32;
    let max_y = pts.iter().map(|p| p.1).fold(f32::NEG_INFINITY, f32::max).ceil() as i32;
    let n = pts.len();
    for y in min_y..=max_y {
        let fy = y as f32 + 0.5;
        let mut xs: Vec<f32> = Vec::new();
        for i in 0..n {
            let (x1, y1) = pts[i];
            let (x2, y2) = pts[(i + 1) % n];
            if (y1 <= fy && y2 > fy) || (y2 <= fy && y1 > fy) {
                let t = (fy - y1) / (y2 - y1);
                xs.push(x1 + t * (x2 - x1));
            }
        }
        xs.sort_by(|a, b| a.partial_cmp(b).unwrap_or(std::cmp::Ordering::Equal));
        let mut k = 0;
        while k + 1 < xs.len() {
            let xa = xs[k];
            let xb = xs[k + 1];
            let start = xa.floor() as i32;
            let end = xb.ceil() as i32;
            for x in start..end {
                let pc = x as f32 + 0.5;
                if pc >= xa && pc <= xb {
                    c.blend(x, y, color, 1.0);
                }
            }
            k += 2;
        }
    }
}

pub fn folder(c: &mut Canvas, cx: f32, cy: f32, s: f32) {
    let body = lumen_ui::Rect::new(
        (cx - s * 0.5) as i32,
        (cy - s * 0.28) as i32,
        s as i32,
        (s * 0.68) as i32,
    );
    let tab = lumen_ui::Rect::new(
        (cx - s * 0.5) as i32,
        (cy - s * 0.44) as i32,
        (s * 0.46) as i32,
        (s * 0.28) as i32,
    );
    c.round_rect(tab, s * 0.10, AMBER);
    c.round_rect(body, s * 0.12, AMBER);
    // блик-полоска сверху
    c.round_rect(
        lumen_ui::Rect::new(
            body.x + (s * 0.12) as i32,
            body.y + (s * 0.10) as i32,
            (s * 0.6) as i32,
            (s * 0.07) as i32,
        ),
        s * 0.04,
        0xF9DA9C,
    );
}

pub fn file_icon(c: &mut Canvas, cx: f32, cy: f32, s: f32, color: u32) {
    let r = lumen_ui::Rect::new(
        (cx - s * 0.33) as i32,
        (cy - s * 0.45) as i32,
        (s * 0.66) as i32,
        (s * 0.9) as i32,
    );
    c.round_rect(r, s * 0.12, 0x24344F);
    c.round_rect_stroke(r, s * 0.12, color, 1.2);
    let lx = r.x + (s * 0.16) as i32;
    let lw = (s * 0.34) as i32;
    for i in 0..3 {
        let ly = r.y + (s * 0.30 + i as f32 * s * 0.15) as i32;
        c.round_rect(
            lumen_ui::Rect::new(lx, ly, if i == 2 { lw * 2 / 3 } else { lw }, (s * 0.05).max(1.5) as i32),
            1.0,
            color,
        );
    }
}

pub fn notepad_icon(c: &mut Canvas, cx: f32, cy: f32, s: f32) {
    let r = lumen_ui::Rect::new(
        (cx - s * 0.36) as i32,
        (cy - s * 0.46) as i32,
        (s * 0.72) as i32,
        (s * 0.92) as i32,
    );
    c.round_rect(r, s * 0.14, 0xCDEBDE);
    // верхняя плашка
    c.round_rect(
        lumen_ui::Rect::new(r.x, r.y, r.w, (s * 0.2) as i32),
        s * 0.14,
        MINT,
    );
    let lx = r.x + (s * 0.14) as i32;
    let lw = (s * 0.44) as i32;
    for i in 0..3 {
        let ly = r.y + (s * 0.36 + i as f32 * s * 0.16) as i32;
        c.round_rect(
            lumen_ui::Rect::new(lx, ly, if i == 2 { lw * 2 / 3 } else { lw }, (s * 0.055).max(1.5) as i32),
            1.0,
            0x2C5A4A,
        );
    }
}

pub fn minecraft_icon(c: &mut Canvas, cx: f32, cy: f32, s: f32) {
    // Блок травы: земля + зелёная «шапка»
    let body = lumen_ui::Rect::new(
        (cx - s * 0.46) as i32,
        (cy - s * 0.40) as i32,
        (s * 0.92) as i32,
        (s * 0.82) as i32,
    );
    c.round_rect(body, s * 0.10, 0x8A5A3C);
    let top = lumen_ui::Rect::new(
        body.x,
        body.y - (s * 0.07) as i32,
        body.w,
        (s * 0.36) as i32,
    );
    c.round_rect(top, s * 0.10, 0x62C168);
    // пиксельные акценты
    let px = (s * 0.14) as i32;
    c.fill_rect(body.x + (s * 0.20) as i32, body.y + (s * 0.52) as i32, px, px, 0x6F452C);
    c.fill_rect(body.x + (s * 0.62) as i32, body.y + (s * 0.38) as i32, px, px, 0x6F452C);
    c.fill_rect(body.x + (s * 0.68) as i32, body.y + (s * 0.16) as i32, px, px, 0x3F9A4A);
    c.fill_rect(body.x + (s * 0.16) as i32, body.y + (s * 0.16) as i32, px, px, 0x8BE08F);
}

pub fn home_icon(c: &mut Canvas, cx: f32, cy: f32, s: f32, color: u32) {
    let d = s * 0.36;
    let gap = s * 0.14;
    let start_x = cx - d - gap / 2.0;
    let start_y = cy - d - gap / 2.0;
    for i in 0..2 {
        for j in 0..2 {
            let x = (start_x + j as f32 * (d + gap)) as i32;
            let y = (start_y + i as f32 * (d + gap)) as i32;
            c.round_rect(
                lumen_ui::Rect::new(x, y, d as i32, d as i32),
                d * 0.28,
                color,
            );
        }
    }
}

pub fn power_icon(c: &mut Canvas, cx: f32, cy: f32, r: f32, color: u32) {
    // Дуга окружности с разрывом сверху
    let steps = 26;
    let start = -std::f32::consts::FRAC_PI_2 + 0.62;
    let end = std::f32::consts::PI * 1.5 - 0.62;
    let mut prev: Option<(f32, f32)> = None;
    for i in 0..=steps {
        let t = start + (end - start) * i as f32 / steps as f32;
        let p = (cx + r * t.cos(), cy + r * t.sin());
        if let Some(q) = prev {
            c.line(q.0 as i32, q.1 as i32, p.0 as i32, p.1 as i32, color);
            c.line(q.0 as i32 + 1, q.1 as i32, p.0 as i32 + 1, p.1 as i32, color);
            c.line(q.0 as i32, q.1 as i32 + 1, p.0 as i32, p.1 as i32 + 1, color);
        }
        prev = Some(p);
    }
    // вертикальная черта
    let tx = cx as i32;
    let y0 = (cy - r * 1.05) as i32;
    let y1 = (cy - r * 0.15) as i32;
    c.fill_rect(tx - 1, y0, 3, y1 - y0, color);
}

pub fn close_icon(c: &mut Canvas, cx: f32, cy: f32, r: f32, color: u32) {
    let d = r * 0.45;
    c.line((cx - d) as i32, (cy - d) as i32, (cx + d) as i32, (cy + d) as i32, color);
    c.line((cx - d) as i32 + 1, (cy - d) as i32, (cx + d) as i32 + 1, (cy + d) as i32, color);
    c.line((cx + d) as i32, (cy - d) as i32, (cx - d) as i32, (cy + d) as i32, color);
    c.line((cx + d) as i32 + 1, (cy - d) as i32, (cx - d) as i32 + 1, (cy + d) as i32, color);
}

pub fn back_arrow(c: &mut Canvas, cx: f32, cy: f32, s: f32, color: u32) {
    let x0 = (cx + s * 0.32) as i32;
    let x1 = (cx - s * 0.30) as i32;
    let y = cy as i32;
    c.fill_rect(x1.min(x0), y - 1, (x0 - x1).abs() + 2, 3, color);
    let head = (s * 0.30) as i32;
    for i in 0..=head {
        c.blend(x1 + i, y - 1 - i, color, 1.0);
        c.blend(x1 + i, y + 1 + i, color, 1.0);
        c.blend(x1 + i, y - i, color, 1.0);
        c.blend(x1 + i, y + i, color, 1.0);
    }
}

pub fn play_icon(c: &mut Canvas, cx: f32, cy: f32, s: f32, color: u32) {
    let pts = [
        (cx - s * 0.28, cy - s * 0.42),
        (cx + s * 0.46, cy),
        (cx - s * 0.28, cy + s * 0.42),
    ];
    fill_polygon(c, &pts, color);
}

pub fn check_icon(c: &mut Canvas, cx: f32, cy: f32, s: f32, color: u32) {
    let p1 = (cx - s * 0.42, cy + s * 0.02);
    let p2 = (cx - s * 0.10, cy + s * 0.32);
    let p3 = (cx + s * 0.46, cy - s * 0.34);
    let mut draw = |a: (f32, f32), b: (f32, f32)| {
        c.line(a.0 as i32, a.1 as i32, b.0 as i32, b.1 as i32, color);
        c.line(a.0 as i32 + 1, a.1 as i32, b.0 as i32 + 1, b.1 as i32, color);
        c.line(a.0 as i32, a.1 as i32 + 1, b.0 as i32, b.1 as i32 + 1, color);
    };
    draw(p1, p2);
    draw(p2, p3);
}

pub fn caret(c: &mut Canvas, x: i32, y: i32, color: u32) {
    let pts = [
        (x as f32, y as f32),
        (x as f32, y as f32 + 18.0),
        (x as f32 + 4.5, y as f32 + 13.8),
        (x as f32 + 7.8, y as f32 + 20.6),
        (x as f32 + 10.4, y as f32 + 19.4),
        (x as f32 + 7.2, y as f32 + 12.8),
        (x as f32 + 13.0, y as f32 + 12.8),
    ];
    fill_polygon(c, &pts, color);
    for i in 0..pts.len() {
        let a = pts[i];
        let b = pts[(i + 1) % pts.len()];
        c.line(a.0 as i32, a.1 as i32, b.0 as i32, b.1 as i32, 0x0A0F1A);
    }
}

pub fn java_icon(c: &mut Canvas, cx: f32, cy: f32, s: f32) {
    // Чашка кофе (Java): чашка + ручка + пар
    let cup = lumen_ui::Rect::new(
        (cx - s * 0.34) as i32,
        (cy - s * 0.10) as i32,
        (s * 0.56) as i32,
        (s * 0.50) as i32,
    );
    c.round_rect(cup, s * 0.16, 0xD9A066);
    c.circle_stroke(cx + s * 0.26, cy + s * 0.12, s * 0.16, s * 0.08, 0xD9A066);
    for i in 0..2 {
        let sx = (cx - s * 0.12 + i as f32 * s * 0.2) as i32;
        let top = (cy - s * 0.48) as i32;
        let bot = (cy - s * 0.18) as i32;
        c.fill_rect(sx, top, 2, (bot - top) as i32, 0xBFD4F2);
    }
}

/// Общая подложка иконки приложения: скруглённый квадрат с бликом сверху.
pub fn tile(c: &mut Canvas, cx: f32, cy: f32, s: f32, color: u32) {
    let r = lumen_ui::Rect::new(
        (cx - s * 0.5) as i32,
        (cy - s * 0.5) as i32,
        s as i32,
        s as i32,
    );
    c.round_rect(r, s * 0.24, color);
    // мягкий блик в верхней трети
    c.round_rect_a(
        lumen_ui::Rect::new(r.x + (s * 0.10) as i32, r.y + (s * 0.06) as i32, r.w - (s * 0.20) as i32, (s * 0.34) as i32),
        s * 0.16,
        0xFFFFFF,
        0.10,
    );
    c.round_rect_stroke_a(r, s * 0.24, 0xFFFFFF, 0.16, 1.0);
}

pub fn launchpad_icon(c: &mut Canvas, cx: f32, cy: f32, s: f32) {
    tile(c, cx, cy, s, 0x2A3B5E);
    let d = s * 0.17;
    let gap = s * 0.10;
    let start = cx - (d * 1.5 + gap);
    let start_y = cy - (d * 1.5 + gap);
    let cols = [0xA9C8FF, 0x6FE3B0, 0xF0C36B, 0xF07C7C, 0xE9EEF8, 0xB59CFF];
    for i in 0..3 {
        for j in 0..3 {
            let color = cols[(i * 3 + j) % cols.len()];
            c.round_rect(
                lumen_ui::Rect::new(
                    (start + j as f32 * (d + gap)) as i32,
                    (start_y + i as f32 * (d + gap)) as i32,
                    d as i32,
                    d as i32,
                ),
                d * 0.3,
                color,
            );
        }
    }
}

pub fn browser_icon(c: &mut Canvas, cx: f32, cy: f32, s: f32) {
    tile(c, cx, cy, s, 0x1E5FC9);
    // циферблат компаса
    let r = s * 0.30;
    c.circle(cx, cy, r, 0xDDEBFF);
    c.circle_stroke(cx, cy, r, (s * 0.035).max(1.5), 0x14366E);
    for i in 0..4 {
        let a = i as f32 * std::f32::consts::FRAC_PI_2;
        let x = cx + (r * 0.82) * a.cos();
        let y = cy + (r * 0.82) * a.sin();
        c.circle(x, y, (s * 0.028).max(1.2), 0x1E5FC9);
    }
    // стрелка: красная и белая половины
    let tip = (cx + r * 0.62, cy - r * 0.62);
    let tail = (cx - r * 0.62, cy + r * 0.62);
    let side1 = (cx + r * 0.34, cy + r * 0.10);
    let side2 = (cx - r * 0.10, cy - r * 0.34);
    fill_polygon(c, &[tip, side1, tail], 0xF07C7C);
    fill_polygon(c, &[tip, side2, tail], 0xFFFFFF);
    c.circle(cx, cy, (s * 0.05).max(1.5), 0x14366E);
}

pub fn tasks_icon(c: &mut Canvas, cx: f32, cy: f32, s: f32) {
    tile(c, cx, cy, s, 0x18233A);
    c.round_rect_stroke_a(
        lumen_ui::Rect::new((cx - s * 0.32) as i32, (cy - s * 0.27) as i32, (s * 0.64) as i32, (s * 0.54) as i32),
        s * 0.10,
        0x4E6A9A,
        1.0,
        (s * 0.05).max(1.4),
    );
    // столбики-гистограмма
    let bx = cx - s * 0.20;
    let base_y = cy + s * 0.17;
    for (i, h) in [0.16f32, 0.30, 0.22, 0.36, 0.26].iter().enumerate() {
        let bw = (s * 0.075).max(2.0) as i32;
        let bh = (s * *h).max(2.0) as i32;
        c.round_rect(
            lumen_ui::Rect::new((bx + i as f32 * s * 0.10) as i32, (base_y - bh as f32) as i32, bw, bh),
            1.5,
            if i == 1 || i == 3 { 0x6FE3B0 } else { 0x6D9EFF },
        );
    }
}

pub fn compat_icon(c: &mut Canvas, cx: f32, cy: f32, s: f32) {
    tile(c, cx, cy, s, 0x37306B);
    // две «детали» пазла: .deb (синяя) и .exe (тёплая)
    let a = lumen_ui::Rect::new((cx - s * 0.30) as i32, (cy - s * 0.24) as i32, (s * 0.36) as i32, (s * 0.36) as i32);
    c.round_rect(a, s * 0.10, 0x6D9EFF);
    let b = lumen_ui::Rect::new((cx - s * 0.04) as i32, (cy - s * 0.04) as i32, (s * 0.36) as i32, (s * 0.36) as i32);
    c.round_rect(b, s * 0.10, 0xF0C36B);
    c.circle((cx + s * 0.06) as f32, (cy - s * 0.02) as f32, s * 0.08, 0x6D9EFF);
    c.circle((cx - s * 0.06) as f32, (cy + s * 0.04) as f32, s * 0.08, 0xF0C36B);
    // выемки-пазы
    c.circle((cx + s * 0.06) as f32, (cy - s * 0.02) as f32, s * 0.045, 0x37306B);
    c.circle((cx - s * 0.06) as f32, (cy + s * 0.04) as f32, s * 0.045, 0x37306B);
}

pub fn forward_arrow(c: &mut Canvas, cx: f32, cy: f32, s: f32, color: u32) {
    let x0 = (cx - s * 0.32) as i32;
    let x1 = (cx + s * 0.30) as i32;
    let y = cy as i32;
    c.fill_rect(x0.min(x1), y - 1, (x0 - x1).abs() + 2, 3, color);
    let head = (s * 0.30) as i32;
    for i in 0..=head {
        c.blend(x1 - i, y - 1 - i, color, 1.0);
        c.blend(x1 - i, y + 1 + i, color, 1.0);
        c.blend(x1 - i, y - i, color, 1.0);
        c.blend(x1 - i, y + i, color, 1.0);
    }
}

pub fn reload_icon(c: &mut Canvas, cx: f32, cy: f32, s: f32, color: u32) {
    let r = s * 0.40;
    let steps = 24;
    let start = -std::f32::consts::FRAC_PI_2 + 0.5;
    let end = std::f32::consts::PI * 1.5 - 0.15;
    let mut prev: Option<(f32, f32)> = None;
    for i in 0..=steps {
        let t = start + (end - start) * i as f32 / steps as f32;
        let p = (cx + r * t.cos(), cy + r * t.sin());
        if let Some(q) = prev {
            for d in 0..2 {
                c.line(q.0 as i32 + d, q.1 as i32, p.0 as i32 + d, p.1 as i32, color);
                c.line(q.0 as i32, q.1 as i32 + d, p.0 as i32, p.1 as i32 + d, color);
            }
        }
        prev = Some(p);
    }
    // наконечник стрелки у начала дуги
    let ax = cx + r * start.cos();
    let ay = cy + r * start.sin();
    let pts = [
        (ax + s * 0.12, ay - s * 0.16),
        (ax - s * 0.10, ay - s * 0.12),
        (ax + s * 0.06, ay + s * 0.14),
    ];
    fill_polygon(c, &pts, color);
}

pub fn home_house(c: &mut Canvas, cx: f32, cy: f32, s: f32, color: u32) {
    let roof = (cx, cy - s * 0.34);
    let l = (cx - s * 0.42, cy - s * 0.02);
    let r = (cx + s * 0.42, cy - s * 0.02);
    fill_polygon(c, &[roof, l, (cx - s * 0.30, cy - s * 0.02), (cx + s * 0.30, cy - s * 0.02), r], color);
    let body = lumen_ui::Rect::new(
        (cx - s * 0.28) as i32,
        (cy - s * 0.02) as i32,
        (s * 0.56) as i32,
        (s * 0.36) as i32,
    );
    c.round_rect(body, s * 0.05, color);
    let door = lumen_ui::Rect::new(
        (cx - s * 0.08) as i32,
        (cy + s * 0.12) as i32,
        (s * 0.16) as i32,
        (s * 0.22) as i32,
    );
    // дверь вырезается цветом фона окна: используем тёмный оттенок
    c.round_rect(door, s * 0.03, 0x14203A);
}

pub fn settings_icon(c: &mut Canvas, cx: f32, cy: f32, s: f32) {
    // Шестерёнка: 8 зубцов, кольцо и отверстие в центре.
    let col = 0x9DB8E8;
    let r = s * 0.38;
    for i in 0..8 {
        let a = i as f32 * std::f32::consts::FRAC_PI_4;
        let tx = cx + a.cos() * r * 1.18;
        let ty = cy + a.sin() * r * 1.18;
        c.circle(tx, ty, (s * 0.13).max(1.5), col);
    }
    c.circle(cx, cy, r * 1.08, col);
    c.circle(cx, cy, r * 0.62, 0x16233A);
    c.circle(cx, cy, r * 0.24, col);
}

pub fn update_icon(c: &mut Canvas, cx: f32, cy: f32, s: f32) {
    // Центр обновлений: зелёная плитка, круговая стрелка и галочка.
    tile(c, cx, cy, s, 0x17604B);
    let col = 0xE9FBF3;
    let r = s * 0.27;
    let steps = 28;
    let start = -std::f32::consts::PI * 0.35;
    let end = std::f32::consts::PI * 1.40;
    let mut prev: Option<(f32, f32)> = None;
    for i in 0..=steps {
        let t = start + (end - start) * i as f32 / steps as f32;
        let p = (cx + r * t.cos(), cy + r * t.sin());
        if let Some(q) = prev {
            for d in 0..2 {
                c.line(q.0 as i32 + d, q.1 as i32, p.0 as i32 + d, p.1 as i32, col);
                c.line(q.0 as i32, q.1 as i32 + d, p.0 as i32, p.1 as i32 + d, col);
            }
        }
        prev = Some(p);
    }
    let ax = cx + r * start.cos();
    let ay = cy + r * start.sin();
    let pts = [
        (ax + s * 0.13, ay - s * 0.11),
        (ax - s * 0.09, ay - s * 0.10),
        (ax + s * 0.05, ay + s * 0.14),
    ];
    fill_polygon(c, &pts, col);
    check_icon(c, cx, cy + s * 0.02, s * 0.24, 0x6FE3B0);
}

pub fn drive_icon(c: &mut Canvas, cx: f32, cy: f32, s: f32) {
    // Горизонтальный накопитель: корпус, передняя панель и зелёный светодиод.
    let body = lumen_ui::Rect::new((cx - s * 0.62) as i32, (cy - s * 0.42) as i32, (s * 1.24) as i32, (s * 0.84) as i32);
    c.round_rect(body, s * 0.18, 0x7FA2D8);
    c.round_rect(lumen_ui::Rect::new(body.x + (s * 0.1) as i32, body.y + (s * 0.1) as i32, (s * 1.04) as i32, (s * 0.26) as i32), s * 0.08, 0xC4D6F2);
    c.round_rect(lumen_ui::Rect::new(body.x + (s * 0.1) as i32, body.y + (s * 0.48) as i32, (s * 1.04) as i32, (s * 0.26) as i32), s * 0.08, 0x4A6599);
    c.circle(body.x as f32 + s * 1.02, body.y as f32 + s * 0.61, (s * 0.06).max(1.4), 0x6FE3B0);
}

pub fn drive_card_icon(c: &mut Canvas, cx: f32, cy: f32, s: f32) {
    // Крупная иконка диска для плиток «Устройства и диски».
    let body = lumen_ui::Rect::new((cx - s * 0.55) as i32, (cy - s * 0.55) as i32, (s * 1.1) as i32, (s * 0.72) as i32);
    c.round_rect(body, s * 0.2, 0x8FB2E8);
    c.round_rect(lumen_ui::Rect::new(body.x + (s * 0.1) as i32, body.y + (s * 0.1) as i32, (s * 0.9) as i32, (s * 0.2) as i32), s * 0.08, 0xD6E3F7);
    c.round_rect(lumen_ui::Rect::new(body.x + (s * 0.1) as i32, body.y + (s * 0.4) as i32, (s * 0.9) as i32, (s * 0.2) as i32), s * 0.08, 0x5B7BB5);
    c.circle(body.x as f32 + s * 0.96, body.y as f32 + s * 0.5, (s * 0.06).max(1.6), 0x6FE3B0);
    // подставка
    let stand = lumen_ui::Rect::new((cx - s * 0.42) as i32, (cy + s * 0.2) as i32, (s * 0.84) as i32, (s * 0.14) as i32);
    c.round_rect(stand, s * 0.06, 0x5B7BB5);
}

pub fn pc_icon(c: &mut Canvas, cx: f32, cy: f32, s: f32) {
    // Монитор «Этот компьютер».
    let scr = lumen_ui::Rect::new((cx - s * 0.6) as i32, (cy - s * 0.5) as i32, (s * 1.2) as i32, (s * 0.8) as i32);
    c.round_rect(scr, s * 0.14, 0x7FA2D8);
    let inner = lumen_ui::Rect::new(scr.x + (s * 0.1) as i32, scr.y + (s * 0.1) as i32, (s * 1.0) as i32, (s * 0.56) as i32);
    c.round_rect(inner, s * 0.08, 0x16233A);
    c.round_rect(lumen_ui::Rect::new((cx - s * 0.1) as i32, (cy + s * 0.3) as i32, (s * 0.2) as i32, (s * 0.16) as i32), s * 0.03, 0x7FA2D8);
    c.round_rect(lumen_ui::Rect::new((cx - s * 0.34) as i32, (cy + s * 0.42) as i32, (s * 0.68) as i32, (s * 0.1) as i32), s * 0.04, 0x7FA2D8);
}

pub fn installer_icon(c: &mut Canvas, cx: f32, cy: f32, s: f32) {
    // Установщик: синяя плитка, стрелка вниз и диск.
    tile(c, cx, cy, s, 0x1E4D8C);
    let col = 0xE9F2FF;
    // стрелка вниз
    c.fill_rect((cx - s * 0.055) as i32, (cy - s * 0.34) as i32, (s * 0.11).max(2.0) as i32, (s * 0.34).max(3.0) as i32, col);
    let pts = [
        (cx - s * 0.2, cy - s * 0.06),
        (cx + s * 0.2, cy - s * 0.06),
        (cx, cy + s * 0.16),
    ];
    fill_polygon(c, &pts, col);
    // диск-приёмник
    let body = lumen_ui::Rect::new((cx - s * 0.34) as i32, (cy + s * 0.22) as i32, (s * 0.68) as i32, (s * 0.18) as i32);
    c.round_rect(body, s * 0.06, 0x9DB8E8);
    c.circle((body.x as f32) + s * 0.58, (cy + s * 0.31), (s * 0.035).max(1.2), 0x6FE3B0);
}

pub fn graphics_icon(c: &mut Canvas, cx: f32, cy: f32, s: f32) {
    // «Графика»: тёмная плитка, на ней цветной треугольник-призма (RGB).
    tile(c, cx, cy, s, 0x122B4D);
    // экран
    let scr = lumen_ui::Rect::new((cx - s * 0.4) as i32, (cy - s * 0.32) as i32, (s * 0.8) as i32, (s * 0.52) as i32);
    c.round_rect(scr, s * 0.08, 0x0C1E36);
    // треугольник из трёх цветов
    let a = (cx, cy - s * 0.24);
    let b = (cx - s * 0.28, cy + s * 0.12);
    let d = (cx + s * 0.28, cy + s * 0.12);
    let mid = (cx, cy + s * 0.02);
    fill_polygon(c, &[a, mid, (cx - s * 0.14, cy + s * 0.06)], 0xF07C7C);
    fill_polygon(c, &[a, mid, (cx + s * 0.14, cy + s * 0.06)], 0x6FE3B0);
    fill_polygon(c, &[mid, (cx - s * 0.14, cy + s * 0.06), b, d, (cx + s * 0.14, cy + s * 0.06)], 0x6D9EFF);
    // подставка монитора
    c.fill_rect((cx - s * 0.045) as i32, (cy + s * 0.2) as i32, (s * 0.09).max(2.0) as i32, (s * 0.12).max(2.0) as i32, 0x9DB8E8);
    let base = lumen_ui::Rect::new((cx - s * 0.24) as i32, (cy + s * 0.32) as i32, (s * 0.48) as i32, (s * 0.06).max(2.0) as i32);
    c.round_rect(base, s * 0.03, 0x9DB8E8);
}

pub fn steam_icon(c: &mut Canvas, cx: f32, cy: f32, s: f32) {
    // «Steam»: тёмно-синяя плитка с белым «поршнем» (большой круг, рычаг, малый круг).
    tile(c, cx, cy, s, 0x0B2538);
    let white = 0xEAF4FF;
    let bx = cx + s * 0.1;
    let by = cy - s * 0.08;
    let br = s * 0.3;
    let sx = cx - s * 0.28;
    let sy = cy + s * 0.3;
    let sr = s * 0.13;
    // рычаг
    c.line(
        (bx - br * 0.5) as i32,
        (by + br * 0.5) as i32,
        sx as i32,
        sy as i32,
        white,
    );
    c.line(
        (bx - br * 0.5) as i32,
        (by + br * 0.5) as i32 + 1,
        sx as i32,
        sy as i32 + 1,
        white,
    );
    // большой круг
    c.circle_stroke(bx, by, br, 2.2, white);
    c.circle(bx, by, br * 0.42, white);
    // малый круг
    c.circle_stroke(sx, sy, sr, 2.0, white);
    c.circle(sx, sy, sr * 0.45, white);
}
