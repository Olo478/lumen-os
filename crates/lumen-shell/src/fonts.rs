//! Набор шрифтов оболочки (атласы встроены в бинарник).

use lumen_ui::Font;

pub struct Fonts {
    pub f13: Font,
    pub f13b: Font,
    pub f15: Font,
    pub f15b: Font,
    pub f17: Font,
    pub f17b: Font,
    pub f22: Font,
    pub f22b: Font,
    pub f30: Font,
    pub f30b: Font,
    pub f56: Font,
}

impl Fonts {
    pub fn new() -> Fonts {
        Fonts {
            f13: Font::load(include_bytes!("../../../assets/font_13.bin")),
            f13b: Font::load(include_bytes!("../../../assets/font_13b.bin")),
            f15: Font::load(include_bytes!("../../../assets/font_15.bin")),
            f15b: Font::load(include_bytes!("../../../assets/font_15b.bin")),
            f17: Font::load(include_bytes!("../../../assets/font_17.bin")),
            f17b: Font::load(include_bytes!("../../../assets/font_17b.bin")),
            f22: Font::load(include_bytes!("../../../assets/font_22.bin")),
            f22b: Font::load(include_bytes!("../../../assets/font_22b.bin")),
            f30: Font::load(include_bytes!("../../../assets/font_30.bin")),
            f30b: Font::load(include_bytes!("../../../assets/font_30b.bin")),
            f56: Font::load(include_bytes!("../../../assets/font_56.bin")),
        }
    }
}
