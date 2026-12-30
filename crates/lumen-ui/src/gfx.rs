//! Программный рендерер: прямоугольники со скруглением и сглаживанием,
//! линии, круги, градиенты, свечение. Всё в буфере Vec<u32> (0x00RRGGBB).

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Rect {
    pub x: i32,
    pub y: i32,
    pub w: i32,
    pub h: i32,
}

impl Rect {
    pub fn new(x: i32, y: i32, w: i32, h: i32) -> Rect {
        Rect { x, y, w, h }
    }
    pub fn contains(&self, px: i32, py: i32) -> bool {
        px >= self.x && py >= self.y && px < self.x + self.w && py < self.y + self.h
    }
    pub fn right(&self) -> i32 {
        self.x + self.w
    }
    pub fn bottom(&self) -> i32 {
        self.y + self.h
    }
    pub fn inset(&self, d: i32) -> Rect {
        Rect::new(self.x + d, self.y + d, self.w - 2 * d, self.h - 2 * d)
    }
    pub fn center(&self) -> (i32, i32) {
        (self.x + self.w / 2, self.y + self.h / 2)
    }
}

pub struct Canvas {
    pub w: i32,
    pub h: i32,
    pub px: Vec<u32>,
}

#[inline]
fn clamp01(v: f32) -> f32 {
    if v < 0.0 {
        0.0
    } else if v > 1.0 {
        1.0
    } else {
        v
    }
}

/// Целочисленное смешивание (быстрее f32-варианта в горячих циклах рендера).
#[inline]
fn mix(dst: u32, src: u32, a: f32) -> u32 {
    if a <= 0.0 {
        return dst;
    }
    if a >= 1.0 {
        return src;
    }
    let a8 = (a * 256.0 + 0.5) as u32;
    if a8 == 0 {
        return dst;
    }
    if a8 >= 256 {
        return src;
    }
    let ia = 256 - a8;
    let dr = (dst >> 16) & 0xff;
    let dg = (dst >> 8) & 0xff;
    let db = dst & 0xff;
    let sr = (src >> 16) & 0xff;
    let sg = (src >> 8) & 0xff;
    let sb = src & 0xff;
    let r = (dr * ia + sr * a8 + 128) >> 8;
    let g = (dg * ia + sg * a8 + 128) >> 8;
    let b = (db * ia + sb * a8 + 128) >> 8;
    (r << 16) | (g << 8) | b
}

/// Покрытие пикселя (центр px,py) скруглённым прямоугольником.
#[inline]
fn rrect_cov(px: f32, py: f32, x: f32, y: f32, w: f32, h: f32, r: f32) -> f32 {
    if w <= 0.0 || h <= 0.0 {
        return 0.0;
    }
    let cx = x + w * 0.5;
    let cy = y + h * 0.5;
    let mut r = r.min(w * 0.5).min(h * 0.5).max(0.0);
    if r > 0.0 && r < 0.75 {
        r = 0.0;
    }
    let qx = ((px - cx).abs() - (w * 0.5 - r)).max(0.0);
    let qy = ((py - cy).abs() - (h * 0.5 - r)).max(0.0);
    let d = (qx * qx + qy * qy).sqrt() - r;
    clamp01(0.5 - d)
}

impl Canvas {
    /// Смешивает два пикселя (0x00RRGGBB) с прозрачностью src.
    #[inline]
    pub fn blend_pixel_value(dst: u32, src: u32, a: f32) -> u32 {
        mix(dst, src, a)
    }

    pub fn new(w: i32, h: i32) -> Canvas {
        Canvas {
            w,
            h,
            px: vec![0; (w.max(0) * h.max(0)) as usize],
        }
    }

    #[inline]
    pub fn blend(&mut self, x: i32, y: i32, color: u32, a: f32) {
        if x < 0 || y < 0 || x >= self.w || y >= self.h || a <= 0.0 {
            return;
        }
        let idx = (y * self.w + x) as usize;
        self.px[idx] = mix(self.px[idx], color, a);
    }

    #[inline]
    pub fn add(&mut self, x: i32, y: i32, color: u32, a: f32) {
        if x < 0 || y < 0 || x >= self.w || y >= self.h || a <= 0.0 {
            return;
        }
        let idx = (y * self.w + x) as usize;
        let d = self.px[idx];
        let dr = (d >> 16) & 0xff;
        let dg = (d >> 8) & 0xff;
        let db = d & 0xff;
        let sr = (color >> 16) & 0xff;
        let sg = (color >> 8) & 0xff;
        let sb = color & 0xff;
        let r = (dr as f32 + sr as f32 * a).min(255.0) as u32;
        let g = (dg as f32 + sg as f32 * a).min(255.0) as u32;
        let b = (db as f32 + sb as f32 * a).min(255.0) as u32;
        self.px[idx] = (r << 16) | (g << 8) | b;
    }

    pub fn clear(&mut self, color: u32) {
        for p in self.px.iter_mut() {
            *p = color;
        }
    }

    pub fn fill_rect(&mut self, x: i32, y: i32, w: i32, h: i32, color: u32) {
        let x0 = x.max(0);
        let y0 = y.max(0);
        let x1 = (x + w).min(self.w);
        let y1 = (y + h).min(self.h);
        if x0 >= x1 || y0 >= y1 {
            return;
        }
        let a = x0 as usize;
        let b = x1 as usize;
        for yy in y0..y1 {
            let off = (yy * self.w) as usize;
            self.px[off + a..off + b].fill(color);
        }
    }

    pub fn fill_rect_a(&mut self, x: i32, y: i32, w: i32, h: i32, color: u32, alpha: f32) {
        if alpha >= 1.0 {
            self.fill_rect(x, y, w, h, color);
            return;
        }
        let x0 = x.max(0);
        let y0 = y.max(0);
        let x1 = (x + w).min(self.w);
        let y1 = (y + h).min(self.h);
        if x0 >= x1 || y0 >= y1 || alpha <= 0.0 {
            return;
        }
        let a8 = (alpha * 256.0 + 0.5) as u32;
        if a8 == 0 {
            return;
        }
        if a8 >= 256 {
            self.fill_rect(x, y, w, h, color);
            return;
        }
        let ia = 256 - a8;
        let sr = (color >> 16) & 0xff;
        let sg = (color >> 8) & 0xff;
        let sb = color & 0xff;
        let a = x0 as usize;
        let b = x1 as usize;
        for yy in y0..y1 {
            let off = (yy * self.w) as usize;
            let row = &mut self.px[off + a..off + b];
            for p in row.iter_mut() {
                let d = *p;
                let r = (((d >> 16) & 0xff) * ia + sr * a8 + 128) >> 8;
                let g = (((d >> 8) & 0xff) * ia + sg * a8 + 128) >> 8;
                let bl = ((d & 0xff) * ia + sb * a8 + 128) >> 8;
                *p = (r << 16) | (g << 8) | bl;
            }
        }
    }

    /// Заливка скруглённого прямоугольника со сглаживанием краёв.
    pub fn round_rect(&mut self, rect: Rect, radius: f32, color: u32) {
        self.round_rect_a(rect, radius, color, 1.0);
    }

    pub fn round_rect_a(&mut self, rect: Rect, radius: f32, color: u32, alpha: f32) {
        self.round_rect_a_impl(rect, radius, color, alpha, None);
    }

    /// Скруглённый прямоугольник с обрезанием по clip-области.
    /// Внутренние пиксели заливаются без sqrt (быстрый путь), края — со сглаживанием.
    fn round_rect_a_impl(
        &mut self,
        rect: Rect,
        radius: f32,
        color: u32,
        alpha: f32,
        clip: Option<Rect>,
    ) {
        if alpha <= 0.0 || rect.w <= 0 || rect.h <= 0 {
            return;
        }
        let mut x0 = rect.x.max(0);
        let mut y0 = rect.y.max(0);
        let mut x1 = rect.right().min(self.w);
        let mut y1 = rect.bottom().min(self.h);
        if let Some(cl) = clip {
            x0 = x0.max(cl.x).max(0);
            y0 = y0.max(cl.y).max(0);
            x1 = x1.min(cl.right()).min(self.w);
            y1 = y1.min(cl.bottom()).min(self.h);
        }
        if x0 >= x1 || y0 >= y1 {
            return;
        }
        let r = radius.min(rect.w as f32 * 0.5).min(rect.h as f32 * 0.5).max(0.0);
        let cx0 = rect.x as f32 + r;
        let cx1 = rect.right() as f32 - r;
        let cy0 = rect.y as f32 + r;
        let cy1 = rect.bottom() as f32 - r;
        let rf = rect.x as f32;
        let rtf = rect.y as f32;
        let rwf = rect.w as f32;
        let rhf = rect.h as f32;
        for yy in y0..y1 {
            let fy = yy as f32 + 0.5;
            let off = (yy * self.w) as usize;
            if fy >= cy0 && fy <= cy1 {
                // средняя часть по вертикали: прямые участки без sqrt
                let sx = (cx0.ceil() as i32).max(x0).min(x1);
                let ex = (cx1.floor() as i32).min(x1).max(sx);
                for xx in x0..sx {
                    let cov = rrect_cov(xx as f32 + 0.5, fy, rf, rtf, rwf, rhf, r);
                    if cov > 0.0 {
                        let idx = off + xx as usize;
                        self.px[idx] = mix(self.px[idx], color, alpha * cov);
                    }
                }
                if sx < ex {
                    if alpha >= 1.0 {
                        self.px[off + sx as usize..off + ex as usize].fill(color);
                    } else {
                        for xx in sx..ex {
                            let idx = off + xx as usize;
                            self.px[idx] = mix(self.px[idx], color, alpha);
                        }
                    }
                }
                for xx in ex..x1 {
                    let cov = rrect_cov(xx as f32 + 0.5, fy, rf, rtf, rwf, rhf, r);
                    if cov > 0.0 {
                        let idx = off + xx as usize;
                        self.px[idx] = mix(self.px[idx], color, alpha * cov);
                    }
                }
            } else {
                // верхняя/нижняя кромка вместе со скруглениями
                for xx in x0..x1 {
                    let cov = rrect_cov(xx as f32 + 0.5, fy, rf, rtf, rwf, rhf, r);
                    if cov > 0.0 {
                        let idx = off + xx as usize;
                        self.px[idx] = mix(self.px[idx], color, alpha * cov);
                    }
                }
            }
        }
    }

    /// Контур скруглённого прямоугольника заданной толщины.
    pub fn round_rect_stroke(&mut self, rect: Rect, radius: f32, color: u32, thickness: f32) {
        self.round_rect_stroke_a(rect, radius, color, thickness, 1.0);
    }

    pub fn round_rect_stroke_a(&mut self, rect: Rect, radius: f32, color: u32, thickness: f32, alpha: f32) {
        if alpha <= 0.0 || rect.w <= 0 || rect.h <= 0 {
            return;
        }
        let t = thickness.max(0.5);
        let pad = (t + 1.5).ceil() as i32;
        let bx0 = (rect.x - pad).max(0);
        let by0 = (rect.y - pad).max(0);
        let bx1 = (rect.right() + pad).min(self.w);
        let by1 = (rect.bottom() + pad).min(self.h);
        let inner_y0 = rect.y + t as i32 + pad;
        let inner_y1 = rect.bottom() - t as i32 - pad;
        let inner_x0 = rect.x + t as i32 + pad;
        let inner_x1 = rect.right() - t as i32 - pad;
        let scan = |this: &mut Canvas, ya: i32, yb: i32, xa: i32, xb: i32| {
            for yy in ya.max(by0)..yb.min(by1) {
                let fy = yy as f32 + 0.5;
                let off = (yy * this.w) as usize;
                for xx in xa.max(bx0)..xb.min(bx1) {
                    let fx = xx as f32 + 0.5;
                    let outer = rrect_cov(fx, fy, rect.x as f32, rect.y as f32, rect.w as f32, rect.h as f32, radius);
                    if outer <= 0.0 {
                        continue;
                    }
                    let inner = if rect.w as f32 > 2.0 * t && rect.h as f32 > 2.0 * t {
                        rrect_cov(
                            fx,
                            fy,
                            rect.x as f32 + t,
                            rect.y as f32 + t,
                            rect.w as f32 - 2.0 * t,
                            rect.h as f32 - 2.0 * t,
                            (radius - t).max(0.0),
                        )
                    } else {
                        0.0
                    };
                    let cov = (outer - inner).max(0.0);
                    if cov > 0.0 {
                        let idx = off + xx as usize;
                        this.px[idx] = mix(this.px[idx], color, alpha * cov);
                    }
                }
            }
        };
        // верхняя и нижняя полосы — целиком; середина — только левая и правая кромки
        scan(self, by0, inner_y0, bx0, bx1);
        scan(self, inner_y0, inner_y1, bx0, inner_x0);
        scan(self, inner_y0, inner_y1, inner_x1, bx1);
        scan(self, inner_y1, by1, bx0, bx1);
    }

    pub fn circle(&mut self, cx: f32, cy: f32, r: f32, color: u32) {
        let x0 = ((cx - r - 1.0).floor() as i32).max(0);
        let y0 = ((cy - r - 1.0).floor() as i32).max(0);
        let x1 = ((cx + r + 1.0).ceil() as i32).min(self.w);
        let y1 = ((cy + r + 1.0).ceil() as i32).min(self.h);
        for yy in y0..y1 {
            for xx in x0..x1 {
                let dx = xx as f32 + 0.5 - cx;
                let dy = yy as f32 + 0.5 - cy;
                let cov = clamp01(r - (dx * dx + dy * dy).sqrt() + 0.5);
                if cov > 0.0 {
                    let idx = (yy * self.w + xx) as usize;
                    self.px[idx] = mix(self.px[idx], color, cov);
                }
            }
        }
    }

    pub fn circle_stroke(&mut self, cx: f32, cy: f32, r: f32, thickness: f32, color: u32) {
        let x0 = ((cx - r - 2.0).floor() as i32).max(0);
        let y0 = ((cy - r - 2.0).floor() as i32).max(0);
        let x1 = ((cx + r + 2.0).ceil() as i32).min(self.w);
        let y1 = ((cy + r + 2.0).ceil() as i32).min(self.h);
        for yy in y0..y1 {
            for xx in x0..x1 {
                let dx = xx as f32 + 0.5 - cx;
                let dy = yy as f32 + 0.5 - cy;
                let d = (dx * dx + dy * dy).sqrt();
                let cov = clamp01(r + 0.5 - d).min(clamp01(d - (r - thickness) + 0.5));
                if cov > 0.0 {
                    let idx = (yy * self.w + xx) as usize;
                    self.px[idx] = mix(self.px[idx], color, cov);
                }
            }
        }
    }

    /// Линия толщиной 1px (алгоритм Брезенхэма).
    pub fn line(&mut self, x0: i32, y0: i32, x1: i32, y1: i32, color: u32) {
        let dx = (x1 - x0).abs();
        let sx = if x0 < x1 { 1 } else { -1 };
        let dy = -(y1 - y0).abs();
        let sy = if y0 < y1 { 1 } else { -1 };
        let mut err = dx + dy;
        let mut x = x0;
        let mut y = y0;
        let mut guard = 0;
        loop {
            self.blend(x, y, color, 1.0);
            if x == x1 && y == y1 {
                break;
            }
            let e2 = 2 * err;
            if e2 >= dy {
                err += dy;
                x += sx;
            }
            if e2 <= dx {
                err += dx;
                y += sy;
            }
            guard += 1;
            if guard > 10000 {
                break;
            }
        }
    }

    /// Вертикальный градиент на весь холст.
    pub fn gradient_v(&mut self, top: u32, bottom: u32) {
        for y in 0..self.h {
            let t = y as f32 / (self.h.max(1) - 1) as f32;
            let c = mix(top, bottom, t);
            let off = (y * self.w) as usize;
            for x in 0..self.w {
                self.px[off + x as usize] = c;
            }
        }
    }

    /// Мягкое радиальное свечение (аддитивное).
    pub fn glow(&mut self, cx: f32, cy: f32, radius: f32, color: u32, strength: f32) {
        let x0 = ((cx - radius).floor() as i32).max(0);
        let y0 = ((cy - radius).floor() as i32).max(0);
        let x1 = ((cx + radius).ceil() as i32).min(self.w);
        let y1 = ((cy + radius).ceil() as i32).min(self.h);
        for yy in y0..y1 {
            for xx in x0..x1 {
                let dx = xx as f32 + 0.5 - cx;
                let dy = yy as f32 + 0.5 - cy;
                let d = (dx * dx + dy * dy).sqrt();
                if d < radius {
                    let t = 1.0 - d / radius;
                    self.add(xx, yy, color, strength * t * t);
                }
            }
        }
    }

    /// Прямоугольник с обрезанием по clip-области (для текста/строок).
    pub fn fill_rect_clip(&mut self, x: i32, y: i32, w: i32, h: i32, color: u32, clip: Rect) {
        let x0 = x.max(clip.x).max(0);
        let y0 = y.max(clip.y).max(0);
        let x1 = (x + w).min(clip.right()).min(self.w);
        let y1 = (y + h).min(clip.bottom()).min(self.h);
        if x0 >= x1 || y0 >= y1 {
            return;
        }
        let a = x0 as usize;
        let b = x1 as usize;
        for yy in y0..y1 {
            let off = (yy * self.w) as usize;
            self.px[off + a..off + b].fill(color);
        }
    }

    pub fn round_rect_a_clip(&mut self, rect: Rect, radius: f32, color: u32, alpha: f32, clip: Rect) {
        self.round_rect_a_impl(rect, radius, color, alpha, Some(clip));
    }
}
