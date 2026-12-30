//! Обои рабочего стола Lumen OS: встроенные градиентные темы.
//! Выбор обоев доступен в приложении «Настройки» → «Обои».

use lumen_ui::Canvas;

pub struct Wallpaper {
    pub name: &'static str,
    pub bg0: u32,
    pub bg1: u32,
    /// Свечения: (cx, cy, radius, color, alpha) в долях ширины/высоты экрана.
    pub glows: &'static [(f32, f32, f32, u32, f32)],
}

pub const WALLPAPERS: &[Wallpaper] = &[
    Wallpaper {
        name: "Закат",
        bg0: 0x070B13,
        bg1: 0x0C1322,
        glows: &[
            (0.30, 0.46, 0.55, 0x4A3F72, 0.45),
            (0.70, 0.30, 0.45, 0x7A4A3A, 0.35),
            (0.50, 0.80, 0.70, 0x1E2C55, 0.35),
            (0.20, 0.15, 0.35, 0x6FE3B0, 0.07),
        ],
    },
    Wallpaper {
        name: "Океан",
        bg0: 0x04121F,
        bg1: 0x0A2A44,
        glows: &[
            (0.25, 0.35, 0.55, 0x1B6CA8, 0.45),
            (0.75, 0.65, 0.60, 0x0E8F8F, 0.30),
            (0.50, 0.90, 0.70, 0x0B2340, 0.45),
            (0.85, 0.20, 0.35, 0x6FE3B0, 0.10),
        ],
    },
    Wallpaper {
        name: "Лес",
        bg0: 0x06140E,
        bg1: 0x0C2418,
        glows: &[
            (0.30, 0.50, 0.50, 0x2E7D4F, 0.40),
            (0.75, 0.35, 0.45, 0x6AA84F, 0.22),
            (0.50, 0.85, 0.65, 0x10241C, 0.50),
            (0.15, 0.20, 0.30, 0xA8E6CF, 0.08),
        ],
    },
    Wallpaper {
        name: "Ночь",
        bg0: 0x05060F,
        bg1: 0x10142B,
        glows: &[
            (0.35, 0.30, 0.50, 0x3B3F8C, 0.45),
            (0.72, 0.60, 0.50, 0x6C4BB6, 0.28),
            (0.50, 0.90, 0.70, 0x0A0C20, 0.50),
            (0.20, 0.75, 0.35, 0x6D9EFF, 0.08),
        ],
    },
    Wallpaper {
        name: "Рассвет",
        bg0: 0x140B12,
        bg1: 0x2A1726,
        glows: &[
            (0.30, 0.55, 0.55, 0xB5527D, 0.42),
            (0.70, 0.30, 0.50, 0xE08A4F, 0.35),
            (0.50, 0.90, 0.70, 0x2A1630, 0.45),
            (0.10, 0.15, 0.35, 0xF8C8A0, 0.10),
        ],
    },
    Wallpaper {
        name: "Графит",
        bg0: 0x0B0E14,
        bg1: 0x1A2130,
        glows: &[
            (0.30, 0.35, 0.55, 0x3A4A6B, 0.35),
            (0.75, 0.60, 0.50, 0x5C6B8A, 0.22),
            (0.50, 0.90, 0.70, 0x0B0E14, 0.50),
            (0.85, 0.15, 0.30, 0x9DB8E8, 0.08),
        ],
    },
];

/// Строит буфер обоев (Canvas wxh) для темы с индексом idx.
pub fn build(w: i32, h: i32, idx: usize) -> Vec<u32> {
    let wp = &WALLPAPERS[idx.min(WALLPAPERS.len().saturating_sub(1))];
    let mut c = Canvas::new(w, h);
    c.gradient_v(wp.bg0, wp.bg1);
    let wf = w as f32;
    let hf = h as f32;
    for &(gx, gy, gr, col, a) in wp.glows {
        c.glow(wf * gx, hf * gy, wf * gr, col, a);
    }
    c.px
}

/// Надпись-метка на обоях (например «123» в тестовом обновлении): читается из
/// `/etc/lumen-wallpaper-tag` при построении буфера. Пустая строка или
/// отсутствие файла — обои без надписи.
pub fn wallpaper_tag() -> String {
    std::fs::read_to_string("/etc/lumen-wallpaper-tag")
        .map(|s| s.trim().to_string())
        .unwrap_or_default()
}

/// Точечный шрифт 5×7 для цифр и латинских букв (верхний левый бит — левый верх).
fn tag_glyph(ch: char) -> [u8; 7] {
    match ch {
        '0' => [0b01110, 0b10001, 0b10011, 0b10101, 0b11001, 0b10001, 0b01110],
        '1' => [0b00100, 0b01100, 0b00100, 0b00100, 0b00100, 0b00100, 0b01110],
        '2' => [0b01110, 0b10001, 0b00001, 0b00010, 0b00100, 0b01000, 0b11111],
        '3' => [0b11110, 0b00001, 0b00001, 0b01110, 0b00001, 0b00001, 0b11110],
        '4' => [0b00010, 0b00110, 0b01010, 0b10010, 0b11111, 0b00010, 0b00010],
        '5' => [0b11111, 0b10000, 0b10000, 0b11110, 0b00001, 0b00001, 0b11110],
        '6' => [0b00110, 0b01000, 0b10000, 0b11110, 0b10001, 0b10001, 0b01110],
        '7' => [0b11111, 0b00001, 0b00010, 0b00100, 0b01000, 0b01000, 0b01000],
        '8' => [0b01110, 0b10001, 0b10001, 0b01110, 0b10001, 0b10001, 0b01110],
        '9' => [0b01110, 0b10001, 0b10001, 0b01111, 0b00001, 0b00010, 0b01100],
        'A' => [0b01110, 0b10001, 0b10001, 0b11111, 0b10001, 0b10001, 0b10001],
        'B' => [0b11110, 0b10001, 0b10001, 0b11110, 0b10001, 0b10001, 0b11110],
        'C' => [0b01110, 0b10001, 0b10000, 0b10000, 0b10000, 0b10001, 0b01110],
        'D' => [0b11110, 0b10001, 0b10001, 0b10001, 0b10001, 0b10001, 0b11110],
        'E' => [0b11111, 0b10000, 0b10000, 0b11110, 0b10000, 0b10000, 0b11111],
        'F' => [0b11111, 0b10000, 0b10000, 0b11110, 0b10000, 0b10000, 0b10000],
        _ => [0; 7],
    }
}

/// Рисует надпись-метку по центру экрана (крупно, акцентным цветом темы).
pub fn draw_tag(px: &mut [u32], w: i32, h: i32, text: &str) {
    if text.is_empty() || w <= 0 || h <= 0 {
        return;
    }
    const RES: i32 = 14; // размер одного «пикселя» глифа
    const GAP: i32 = 3 * RES;
    let chars: Vec<char> = text.chars().collect();
    let n = chars.len() as i32;
    let total_w = n * 5 * RES + (n - 1) * GAP;
    let total_h = 7 * RES;
    let ox = (w - total_w) / 2;
    let oy = (h - total_h) / 2;
    const COL: u32 = 0x6D9EFF; // ACCENT
    for (i, ch) in chars.iter().enumerate() {
        let g = tag_glyph(*ch);
        let gx = ox + i as i32 * (5 * RES + GAP);
        for row in 0..7 {
            let bits = g[row as usize];
            for col in 0..5 {
                if bits & (1 << (4 - col)) == 0 {
                    continue;
                }
                let x0 = gx + col * RES;
                let y0 = oy + row * RES;
                for dy in 0..RES {
                    let py = y0 + dy;
                    if py < 0 || py >= h {
                        continue;
                    }
                    for dx in 0..RES {
                        let pxx = x0 + dx;
                        if pxx < 0 || pxx >= w {
                            continue;
                        }
                        px[(py * w + pxx) as usize] = COL;
                    }
                }
            }
        }
    }
}

/// То же, что `build`, но дополнительно рисует метку-надпись с обоями.
pub fn build_tagged(w: i32, h: i32, idx: usize, tag: &str) -> Vec<u32> {
    let mut px = build(w, h, idx);
    draw_tag(&mut px, w, h, tag);
    px
}
