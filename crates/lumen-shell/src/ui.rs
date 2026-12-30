//! Общие элементы интерфейса: кнопки, поля ввода, обрезка текста.

use lumen_ui::{Canvas, Font, Rect};

use crate::fonts::Fonts;
use crate::theme::*;

#[derive(Clone, Copy, PartialEq)]
pub enum Btn {
    Primary,
    Ghost,
}

/// Кнопка-«пилюля». Hover/enabled учитываются вызывающим кодом.
pub fn button(
    c: &mut Canvas,
    font: &Font,
    rect: Rect,
    label: &str,
    style: Btn,
    hovered: bool,
    enabled: bool,
) {
    let (bg, fg, border) = match style {
        Btn::Primary => {
            if !enabled {
                (SURFACE_2, TEXT_MUTE, BORDER_SOFT)
            } else if hovered {
                (0x86ADFF, ACCENT_TEXT, 0x86ADFF)
            } else {
                (ACCENT, ACCENT_TEXT, ACCENT)
            }
        }
        Btn::Ghost => {
            if !enabled {
                (SURFACE, TEXT_MUTE, BORDER_SOFT)
            } else if hovered {
                (SURFACE_3, TEXT, ACCENT_DIM)
            } else {
                (SURFACE_2, TEXT_DIM, BORDER_SOFT)
            }
        }
    };
    c.round_rect(rect, 10.0, bg);
    c.round_rect_stroke(rect, 10.0, border, 1.0);
    let tw = font.text_width(label);
    let tx = rect.x + (rect.w - tw) / 2;
    let ty = rect.y + (rect.h - font.line_height) / 2;
    font.draw_clip(c, tx, ty, label, fg, Some(rect));
}

/// Обрезает текст справа, добавляя «…».
pub fn fit_text(font: &Font, text: &str, max_w: i32) -> String {
    if max_w <= 0 {
        return String::new();
    }
    if font.text_width(text) <= max_w {
        return text.to_string();
    }
    let ew = font.text_width("…");
    let mut out = String::new();
    let mut w = ew;
    for ch in text.chars() {
        let cw = font.char_advance(ch);
        if w + cw > max_w {
            break;
        }
        w += cw;
        out.push(ch);
    }
    out.push('…');
    out
}

/// Обрезает текст слева (оставляет конец), добавляя «…».
pub fn fit_left(font: &Font, text: &str, max_w: i32) -> String {
    if max_w <= 0 {
        return String::new();
    }
    if font.text_width(text) <= max_w {
        return text.to_string();
    }
    let ew = font.text_width("…");
    let chars: Vec<char> = text.chars().collect();
    let mut out: Vec<char> = Vec::new();
    let mut w = ew;
    for &ch in chars.iter().rev() {
        let cw = font.char_advance(ch);
        if w + cw > max_w {
            break;
        }
        w += cw;
        out.push(ch);
    }
    out.reverse();
    let mut s = String::from("…");
    s.extend(out);
    s
}

/// Поле ввода с курсором в конце.
pub fn input_field(
    c: &mut Canvas,
    fonts: &Fonts,
    rect: Rect,
    text: &str,
    focused: bool,
    show_caret: bool,
    placeholder: &str,
) {
    c.round_rect(rect, 10.0, FIELD);
    c.round_rect_stroke(rect, 10.0, if focused { ACCENT } else { BORDER }, 1.0);
    let inner = Rect::new(rect.x + 12, rect.y + 1, rect.w - 24, rect.h - 2);
    let cy = rect.y + (rect.h - fonts.f15.line_height) / 2;
    if text.is_empty() {
        fonts
            .f15
            .draw_clip(c, inner.x, cy, placeholder, TEXT_MUTE, Some(inner));
    } else {
        let shown = fit_left(&fonts.f15, text, inner.w - 8);
        fonts
            .f15
            .draw_clip(c, inner.x, cy, &shown, TEXT, Some(inner));
    }
    if focused && show_caret {
        let shown = fit_left(&fonts.f15, text, inner.w - 8);
        let w = fonts.f15.text_width(&shown);
        let x = inner.x + w + 2;
        if x < inner.right() - 2 {
            let h = fonts.f15.line_height.max(16);
            c.fill_rect(x, rect.y + (rect.h - h) / 2, 2, h, ACCENT);
        }
    }
}
