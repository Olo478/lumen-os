//! Коды клавиш Linux input и раскладка US/RU (ЙЦУКЕН).

pub const KEY_ESC: u16 = 1;
pub const KEY_BACKSPACE: u16 = 14;
pub const KEY_TAB: u16 = 15;
pub const KEY_ENTER: u16 = 28;
pub const KEY_LEFTCTRL: u16 = 29;
pub const KEY_LEFTSHIFT: u16 = 42;
pub const KEY_RIGHTSHIFT: u16 = 54;
pub const KEY_LEFTALT: u16 = 56;
pub const KEY_SPACE: u16 = 57;
pub const KEY_CAPSLOCK: u16 = 58;
pub const KEY_RIGHTCTRL: u16 = 97;
pub const KEY_RIGHTALT: u16 = 100;
pub const KEY_HOME: u16 = 102;
pub const KEY_UP: u16 = 103;
pub const KEY_PAGEUP: u16 = 104;
pub const KEY_LEFT: u16 = 105;
pub const KEY_RIGHT: u16 = 106;
pub const KEY_END: u16 = 107;
pub const KEY_DOWN: u16 = 108;
pub const KEY_PAGEDOWN: u16 = 109;
pub const KEY_DELETE: u16 = 111;

pub const KEY_A: u16 = 30;
pub const KEY_C: u16 = 46;
pub const KEY_N: u16 = 49;
pub const KEY_O: u16 = 24;
pub const KEY_S: u16 = 31;
pub const KEY_V: u16 = 47;
pub const KEY_R: u16 = 19;
pub const KEY_L: u16 = 38;

#[derive(Clone, Debug)]
pub struct KeyEvent {
    pub code: u16,
    pub ch: Option<char>,
    pub shift: bool,
    pub ctrl: bool,
    pub alt: bool,
}

const RU_ROW1: [char; 10] = ['й', 'ц', 'у', 'к', 'е', 'н', 'г', 'ш', 'щ', 'з'];
const RU_ROW2: [char; 9] = ['ф', 'ы', 'в', 'а', 'п', 'р', 'о', 'л', 'д'];
const RU_ROW3: [char; 7] = ['я', 'ч', 'с', 'м', 'и', 'т', 'ь'];

/// Преобразует код клавиши в символ с учётом модификаторов.
pub fn map_char(code: u16, shift: bool, caps: bool, ru: bool) -> Option<char> {
    // Буквенные ряды
    let us_row = match code {
        16..=25 => Some((0usize, code - 16, &"qwertyuiop"[..])),
        30..=38 => Some((1, code - 30, &"asdfghjkl"[..])),
        44..=50 => Some((2, code - 44, &"zxcvbnm"[..])),
        _ => None,
    };
    if let Some((row, idx, us)) = us_row {
        let base_us = us.as_bytes()[idx as usize] as char;
        let base_ru = match row {
            0 => RU_ROW1[idx as usize],
            1 => RU_ROW2[idx as usize],
            _ => RU_ROW3[idx as usize],
        };
        let ch = if ru { base_ru } else { base_us };
        let upper = shift ^ caps;
        return Some(if upper {
            ch.to_uppercase().next().unwrap_or(ch)
        } else {
            ch
        });
    }

    let (base, shifted): (Option<char>, Option<char>) = match code {
        2..=11 => {
            let i = (code - 2) as usize;
            let d = "1234567890".as_bytes()[i] as char;
            let s = "!@#$%^&*()".as_bytes()[i] as char;
            (Some(d), Some(s))
        }
        12 => (Some('-'), Some('_')),
        13 => (Some('='), Some('+')),
        26 => {
            if ru {
                (Some('х'), Some('Х'))
            } else {
                (Some('['), Some('{'))
            }
        }
        27 => {
            if ru {
                (Some('ъ'), Some('Ъ'))
            } else {
                (Some(']'), Some('}'))
            }
        }
        39 => {
            if ru {
                (Some('ж'), Some('Ж'))
            } else {
                (Some(';'), Some(':'))
            }
        }
        40 => {
            if ru {
                (Some('э'), Some('Э'))
            } else {
                (Some('\''), Some('"'))
            }
        }
        41 => {
            if ru {
                (Some('ё'), Some('Ё'))
            } else {
                (Some('`'), Some('~'))
            }
        }
        43 => {
            if ru {
                (Some('\\'), Some('/'))
            } else {
                (Some('\\'), Some('|'))
            }
        }
        51 => {
            if ru {
                (Some('б'), Some('Б'))
            } else {
                (Some(','), Some('<'))
            }
        }
        52 => {
            if ru {
                (Some('ю'), Some('Ю'))
            } else {
                (Some('.'), Some('>'))
            }
        }
        53 => {
            if ru {
                (Some('.'), Some(','))
            } else {
                (Some('/'), Some('?'))
            }
        }
        57 => (Some(' '), Some(' ')),
        74 => (Some('-'), Some('-')),
        78 => (Some('+'), Some('+')),
        55 => (Some('*'), Some('*')),
        71..=83 => {
            let kp = match code {
                71 => '7',
                72 => '8',
                73 => '9',
                75 => '4',
                76 => '5',
                77 => '6',
                79 => '1',
                80 => '2',
                81 => '3',
                82 => '0',
                83 => '.',
                _ => ' ',
            };
            (Some(kp), Some(kp))
        }
        98 => (Some('/'), Some('/')),
        96 => (Some('\n'), Some('\n')),
        _ => (None, None),
    };
    if let Some(c) = base {
        return Some(if shift { shifted.unwrap_or(c) } else { c });
    }
    None
}
