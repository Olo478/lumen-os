//! Растровый шрифт из атласа, сгенерированного scripts/gen_fonts.py.
//! Каждый глиф — 8-битная маска покрытия (сглаживание).

use crate::gfx::{Canvas, Rect};
use std::collections::HashMap;

#[derive(Clone, Copy)]
pub struct Glyph {
    pub w: u16,
    pub h: u16,
    pub xoff: i16,
    pub yoff: i16,
    pub adv: i16,
    pub off: u32,
}

pub struct Font {
    pub size: i32,
    pub ascent: i32,
    pub descent: i32,
    pub line_height: i32,
    glyphs: HashMap<char, Glyph>,
    data: &'static [u8],
}

fn le16(b: &[u8]) -> u16 {
    u16::from_le_bytes([b[0], b[1]])
}
fn le16s(b: &[u8]) -> i16 {
    i16::from_le_bytes([b[0], b[1]])
}
fn le32(b: &[u8]) -> u32 {
    u32::from_le_bytes([b[0], b[1], b[2], b[3]])
}

impl Font {
    pub fn load(bytes: &'static [u8]) -> Font {
        let mut glyphs = HashMap::new();
        let mut size = 0;
        let mut ascent = 0;
        let mut descent = 0;
        let mut line_height = 0;
        if bytes.len() < 16 || &bytes[0..4] != b"LFNT" {
            return Font {
                size: 0,
                ascent: 0,
                descent: 0,
                line_height: 0,
                glyphs,
                data: bytes,
            };
        }
        size = le16(&bytes[4..6]) as i32;
        ascent = le16(&bytes[6..8]) as i32;
        descent = le16(&bytes[8..10]) as i32;
        line_height = le16(&bytes[10..12]) as i32;
        let count = le16(&bytes[12..14]) as usize;
        let records = 16 + count * 20;
        if bytes.len() < records {
            return Font {
                size,
                ascent,
                descent,
                line_height,
                glyphs,
                data: bytes,
            };
        }
        for i in 0..count {
            let r = 16 + i * 20;
            let cp = le32(&bytes[r..r + 4]);
            let w = le16(&bytes[r + 4..r + 6]);
            let h = le16(&bytes[r + 6..r + 8]);
            let xoff = le16s(&bytes[r + 8..r + 10]);
            let yoff = le16s(&bytes[r + 10..r + 12]);
            let adv = le16s(&bytes[r + 12..r + 14]);
            let off = le32(&bytes[r + 16..r + 20]);
            if let Some(ch) = char::from_u32(cp) {
                glyphs.insert(
                    ch,
                    Glyph {
                        w,
                        h,
                        xoff,
                        yoff,
                        adv,
                        off,
                    },
                );
            }
        }
        // offset в записях глифов отсчитывается от начала секции данных
        Font {
            size,
            ascent,
            descent,
            line_height,
            glyphs,
            data: &bytes[records..],
        }
    }

    pub fn char_advance(&self, ch: char) -> i32 {
        match self.glyphs.get(&ch) {
            Some(g) => g.adv as i32,
            None => (self.size / 2).max(3),
        }
    }

    pub fn text_width(&self, text: &str) -> i32 {
        text.chars().map(|c| self.char_advance(c)).sum()
    }

    /// Рисует текст; (x, y) — левый верх строки. Возвращает ширину.
    pub fn draw(&self, c: &mut Canvas, x: i32, y: i32, text: &str, color: u32) -> i32 {
        self.draw_clip(c, x, y, text, color, None)
    }

    /// Рисует текст с обрезанием по прямоугольнику.
    pub fn draw_clip(
        &self,
        c: &mut Canvas,
        x: i32,
        y: i32,
        text: &str,
        color: u32,
        clip: Option<Rect>,
    ) -> i32 {
        let mut pen = 0i32;
        let mut cx = x;
        for ch in text.chars() {
            if ch == '\n' {
                continue;
            }
            if let Some(g) = self.glyphs.get(&ch) {
                let adv = g.adv as i32;
                if g.w > 0 && g.h > 0 {
                    let gx = cx + g.xoff as i32;
                    let gy = y + g.yoff as i32;
                    let w = g.w as usize;
                    let h = g.h as usize;
                    let off = g.off as usize;
                    if off + w * h <= self.data.len() {
                        let sr = (color >> 16) & 0xff;
                        let sg = (color >> 8) & 0xff;
                        let sb = color & 0xff;
                        for row in 0..h {
                            let py = gy + row as i32;
                            if py < 0 || py >= c.h {
                                continue;
                            }
                            if let Some(r) = clip {
                                if py < r.y || py >= r.bottom() {
                                    continue;
                                }
                            }
                            let row_off = off + row * w;
                            let base = (py * c.w) as usize;
                            for col in 0..w {
                                let a = self.data[row_off + col];
                                if a == 0 {
                                    continue;
                                }
                                let px = gx + col as i32;
                                if px < 0 || px >= c.w {
                                    continue;
                                }
                                if let Some(r) = clip {
                                    if px < r.x || px >= r.right() {
                                        continue;
                                    }
                                }
                                // a8 = a/255 * 256, целочисленное смешивание без f32
                                let a8 = (a as u32) + ((a as u32) >> 7);
                                let ia = 256 - a8;
                                let idx = base + px as usize;
                                let d = c.px[idx];
                                let r = (((d >> 16) & 0xff) * ia + sr * a8 + 128) >> 8;
                                let g = (((d >> 8) & 0xff) * ia + sg * a8 + 128) >> 8;
                                let b = ((d & 0xff) * ia + sb * a8 + 128) >> 8;
                                c.px[idx] = (r << 16) | (g << 8) | b;
                            }
                        }
                    }
                }
                pen += adv;
                cx += adv;
            } else {
                let adv = (self.size / 2).max(3);
                pen += adv;
                cx += adv;
            }
        }
        pen
    }

    /// Рисует текст с центрированием по ширине области.
    pub fn draw_centered(&self, c: &mut Canvas, rect: Rect, y: i32, text: &str, color: u32) {
        let w = self.text_width(text);
        let x = rect.x + (rect.w - w) / 2;
        self.draw_clip(c, x, y, text, color, Some(rect));
    }

    pub fn draw_right(&self, c: &mut Canvas, right: i32, y: i32, text: &str, color: u32, clip: Rect) {
        let w = self.text_width(text);
        self.draw_clip(c, right - w, y, text, color, Some(clip));
    }

    /// Вертикально центрирует строку в прямоугольнике.
    pub fn draw_vcenter(&self, c: &mut Canvas, x: i32, rect: Rect, text: &str, color: u32) -> i32 {
        let y = rect.y + (rect.h - self.line_height) / 2;
        self.draw(c, x, y, text, color)
    }
}
