//! Приложение «Настройки»: параметры сети (DHCP/вручную), Wi‑Fi и обои рабочего стола.

use std::time::{Duration, Instant};

use lumen_ui::{Canvas, Font, Rect};

use crate::fonts::Fonts;
use crate::keys::{KeyEvent, KEY_BACKSPACE, KEY_ENTER, KEY_ESC, KEY_TAB};
use crate::theme::*;
use crate::ui;
use crate::wallpaper::WALLPAPERS;

use super::net;

const SIDEBAR_W: i32 = 200;

/// Перенос текста по словам с ограничением числа строк (для диагностики Wi‑Fi).
fn wrap_notice(font: &Font, text: &str, max_w: i32, max_lines: usize) -> Vec<String> {
    let mut lines: Vec<String> = Vec::new();
    let mut cur = String::new();
    for word in text.split_whitespace() {
        let cand = if cur.is_empty() {
            word.to_string()
        } else {
            format!("{} {}", cur, word)
        };
        if font.text_width(&cand) <= max_w || cur.is_empty() {
            cur = cand;
        } else {
            lines.push(std::mem::take(&mut cur));
            cur = word.to_string();
        }
    }
    if !cur.is_empty() {
        lines.push(cur);
    }
    if lines.is_empty() {
        lines.push(String::new());
    }
    if lines.len() > max_lines {
        lines.truncate(max_lines);
        if let Some(last) = lines.last_mut() {
            let with_ell = format!("{}…", last);
            *last = ui::fit_text(font, &with_ell, max_w);
        }
    }
    lines
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Field {
    None,
    Ip,
    Mask,
    Gw,
    Dns,
    WifiSsid,
    WifiPass,
}

pub struct SettingsApp {
    tab: usize,
    current_wallpaper: usize,
    pub wallpaper_request: Option<usize>,
    // --- сеть ---
    ifaces: Vec<net::Iface>,
    sel_iface: usize,
    static_mode: bool,
    f_ip: String,
    f_mask: String,
    f_gw: String,
    f_dns: String,
    focus: Field,
    // --- Wi-Fi ---
    networks: Vec<net::WifiNet>,
    wifi_sel: Option<usize>,
    wifi_ssid: String,
    wifi_pass: String,
    wifi_show_pass: bool,
    // --- статус ---
    notice: String,
    notice_ok: bool,
    last_refresh: Instant,
}

fn lerp_color(a: u32, b: u32, t: f32) -> u32 {
    let t = t.clamp(0.0, 1.0);
    let ar = ((a >> 16) & 0xff) as f32;
    let ag = ((a >> 8) & 0xff) as f32;
    let ab = (a & 0xff) as f32;
    let br = ((b >> 16) & 0xff) as f32;
    let bg = ((b >> 8) & 0xff) as f32;
    let bb = (b & 0xff) as f32;
    let r = (ar + (br - ar) * t) as u32;
    let g = (ag + (bg - ag) * t) as u32;
    let bl = (ab + (bb - ab) * t) as u32;
    (r << 16) | (g << 8) | bl
}

impl SettingsApp {
    pub fn new(current_wallpaper: usize) -> SettingsApp {
        let mut app = SettingsApp {
            tab: 0,
            current_wallpaper,
            wallpaper_request: None,
            ifaces: Vec::new(),
            sel_iface: 0,
            static_mode: false,
            f_ip: String::new(),
            f_mask: String::new(),
            f_gw: String::new(),
            f_dns: String::new(),
            focus: Field::None,
            networks: Vec::new(),
            wifi_sel: None,
            wifi_ssid: String::new(),
            wifi_pass: String::new(),
            wifi_show_pass: false,
            notice: String::new(),
            notice_ok: true,
            last_refresh: Instant::now(),
        };
        app.refresh_net(true);
        app
    }

    fn tabs() -> [&'static str; 3] {
        ["Сеть", "Wi-Fi", "Обои"]
    }

    fn tab_rect(area: Rect, i: usize) -> Rect {
        Rect::new(area.x + 8, area.y + 44 + i as i32 * 44, SIDEBAR_W - 16, 38)
    }

    fn content_rect(area: Rect) -> Rect {
        Rect::new(area.x + SIDEBAR_W + 1, area.y, area.w - SIDEBAR_W - 1, area.h)
    }

    fn refresh_net(&mut self, fill_fields: bool) {
        let prev_names: Vec<String> = self.ifaces.iter().map(|i| i.name.clone()).collect();
        self.ifaces = net::snapshot();
        let names: Vec<String> = self.ifaces.iter().map(|i| i.name.clone()).collect();
        let changed = names != prev_names;
        let sel_ok = self
            .ifaces
            .get(self.sel_iface)
            .map(|i| !i.wireless)
            .unwrap_or(false);
        if changed || !sel_ok {
            self.sel_iface = self
                .ifaces
                .iter()
                .position(|i| !i.wireless)
                .unwrap_or(0);
            if fill_fields || changed {
                self.fill_fields();
                return;
            }
        }
        if fill_fields {
            self.fill_fields();
        }
    }

    fn fill_fields(&mut self) {
        if let Some(i) = self.ifaces.get(self.sel_iface) {
            self.f_ip = i.ip_only.clone();
            self.f_mask = i.mask.clone();
            self.f_gw = i.gw.clone();
            self.f_dns = net::read_dns();
        }
    }

    fn wifi_iface(&self) -> Option<&net::Iface> {
        self.ifaces.iter().find(|i| i.wireless)
    }

    /// Периодическое обновление состояния сети (раз в 2 с).
    pub fn poll(&mut self) -> bool {
        if self.last_refresh.elapsed() < Duration::from_millis(2000) {
            return false;
        }
        self.last_refresh = Instant::now();
        let before: Vec<(String, String, String, String)> = self
            .ifaces
            .iter()
            .map(|i| (i.name.clone(), i.ip.clone(), i.gw.clone(), i.state.clone()))
            .collect();
        self.refresh_net(false);
        let after: Vec<(String, String, String, String)> = self
            .ifaces
            .iter()
            .map(|i| (i.name.clone(), i.ip.clone(), i.gw.clone(), i.state.clone()))
            .collect();
        before != after
    }

    // ------------------------------------------------------------- сеть ------

    fn net_card(cr: Rect) -> Rect {
        Rect::new(cr.x + 24, cr.y + 108, cr.w - 48, 152)
    }

    fn net_mode_rects(cr: Rect) -> (Rect, Rect) {
        let my = Self::net_card(cr).bottom() + 14;
        (
            Rect::new(cr.x + 24, my, 108, 30),
            Rect::new(cr.x + 24 + 116, my, 108, 30),
        )
    }

    fn net_field_rects(cr: Rect) -> [(Field, Rect); 4] {
        let top = Self::net_card(cr).bottom() + 14 + 44;
        let col_w = (cr.w - 48 - 18) / 2;
        let x1 = cr.x + 24;
        let x2 = x1 + col_w + 18;
        [
            (Field::Ip, Rect::new(x1, top + 20, col_w, 38)),
            (Field::Mask, Rect::new(x2, top + 20, col_w, 38)),
            (Field::Gw, Rect::new(x1, top + 90, col_w, 38)),
            (Field::Dns, Rect::new(x2, top + 90, col_w, 38)),
        ]
    }

    fn net_btn_rects(cr: Rect) -> (Rect, Rect) {
        let by = Self::net_field_rects(cr)[2].1.bottom() + 16;
        (
            Rect::new(cr.x + 24, by, 220, 38),
            Rect::new(cr.x + 24 + 232, by, 120, 38),
        )
    }

    fn net_ping_rect(cr: Rect) -> Rect {
        let (_primary, refresh) = Self::net_btn_rects(cr);
        Rect::new(refresh.right() + 12, refresh.y, 186, 38)
    }

    fn wired_indexes(&self) -> Vec<usize> {
        self.ifaces
            .iter()
            .enumerate()
            .filter(|(_, i)| !i.wireless)
            .map(|(idx, _)| idx)
            .collect()
    }

    fn apply_action(&mut self) {
        let name = match self.ifaces.get(self.sel_iface) {
            Some(i) if !i.wireless => i.name.clone(),
            _ => {
                self.notice = "Проводной интерфейс не найден".to_string();
                self.notice_ok = false;
                return;
            }
        };
        let (ok, msg) = if self.static_mode {
            net::apply_static(&name, &self.f_ip, &self.f_mask, &self.f_gw, &self.f_dns)
        } else {
            net::apply_dhcp(&name)
        };
        crate::klog(&format!("network: {}", msg));
        self.notice = msg;
        self.notice_ok = ok;
        self.focus = Field::None;
        self.refresh_net(false);
        if ok && !self.static_mode {
            self.fill_fields();
        }
    }

    // ------------------------------------------------------------- Wi-Fi ----

    fn wifi_scan_rect(cr: Rect) -> Rect {
        Rect::new(cr.x + 24, cr.y + 96, 170, 36)
    }
    fn wifi_disc_rect(cr: Rect) -> Rect {
        Rect::new(cr.x + 24 + 178, cr.y + 96, 130, 36)
    }
    fn wifi_row_rect(cr: Rect, i: usize) -> Rect {
        Rect::new(cr.x + 24, cr.y + 148 + i as i32 * 40, cr.w - 48, 36)
    }
    fn wifi_visible_rows(cr: Rect) -> usize {
        (((cr.h - 116 - 148 - 8) / 40).max(1)) as usize
    }
    fn wifi_field_rects(cr: Rect) -> (Rect, Rect, Rect) {
        let y = cr.y + cr.h - 86;
        let x = cr.x + 24;
        (
            Rect::new(x + 0, y, 232, 36),
            Rect::new(x + 248, y, 232, 36),
            Rect::new(x + 496, y, 160, 36),
        )
    }
    /// Небольшая кнопка «Показать/Скрыть» справа от подписи «Пароль».
    fn wifi_show_rect(cr: Rect) -> Rect {
        let (_r_ssid, r_pass, _r_conn) = Self::wifi_field_rects(cr);
        Rect::new(r_pass.right() - 96, r_pass.y - 27, 96, 23)
    }

    fn scan_wifi(&mut self) {
        let name = match self.wifi_iface() {
            Some(i) => i.name.clone(),
            None => {
                self.notice = "Wi-Fi-адаптер не найден".to_string();
                self.notice_ok = false;
                return;
            }
        };
        let (ok, msg) = match net::wifi_scan(&name) {
            Ok(list) => {
                let n = list.len();
                self.networks = list;
                self.wifi_sel = None;
                (true, format!("Найдено сетей: {}", n))
            }
            Err(e) => (false, e),
        };
        self.notice = msg;
        self.notice_ok = ok;
        self.refresh_net(false);
    }

    fn connect_wifi(&mut self) {
        let name = match self.wifi_iface() {
            Some(i) => i.name.clone(),
            None => {
                self.notice = "Wi-Fi-адаптер не найден".to_string();
                self.notice_ok = false;
                return;
            }
        };
        let (ok, msg) = net::wifi_connect(&name, &self.wifi_ssid, &self.wifi_pass);
        crate::klog(&format!("wifi: {}", msg));
        self.notice = msg;
        self.notice_ok = ok;
        self.focus = Field::None;
        self.refresh_net(false);
    }

    fn disconnect_wifi(&mut self) {
        let name = match self.wifi_iface() {
            Some(i) => i.name.clone(),
            None => return,
        };
        net::wifi_disconnect(&name);
        self.notice = "Wi-Fi отключён".to_string();
        self.notice_ok = true;
        self.refresh_net(false);
    }

    // ------------------------------------------------------------- обои -----

    fn wp_card_rects(cr: Rect) -> Vec<Rect> {
        let cols = 3;
        let gap = 16;
        let card_w = (cr.w - 48 - (cols - 1) * gap) / cols;
        let preview_h = ((card_w as f32) * 0.5625) as i32;
        let card_h = preview_h + 38;
        let mut v = Vec::new();
        for idx in 0..WALLPAPERS.len() {
            let col = (idx % cols as usize) as i32;
            let row = (idx / cols as usize) as i32;
            v.push(Rect::new(
                cr.x + 24 + col * (card_w + gap),
                cr.y + 74 + row * (card_h + 18),
                card_w,
                card_h,
            ));
        }
        v
    }

    // ------------------------------------------------------------- ввод -----

    fn visible_fields(&self) -> Vec<Field> {
        match self.tab {
            0 => vec![Field::Ip, Field::Mask, Field::Gw, Field::Dns],
            1 => vec![Field::WifiSsid, Field::WifiPass],
            _ => Vec::new(),
        }
    }

    pub fn on_click(&mut self, x: i32, y: i32, area: Rect, _fonts: &Fonts) {
        for i in 0..3 {
            if Self::tab_rect(area, i).contains(x, y) {
                if self.tab != i {
                    self.tab = i;
                    self.focus = Field::None;
                    self.notice.clear();
                    if i == 0 {
                        self.refresh_net(true);
                    } else {
                        self.refresh_net(false);
                    }
                }
                return;
            }
        }
        let cr = Self::content_rect(area);
        if !cr.contains(x, y) {
            self.focus = Field::None;
            return;
        }
        match self.tab {
            0 => self.click_net(x, y, cr),
            1 => self.click_wifi(x, y, cr),
            _ => self.click_wallpaper(x, y, cr),
        }
    }

    fn click_net(&mut self, x: i32, y: i32, cr: Rect) {
        // вкладки интерфейсов
        let wired = self.wired_indexes();
        for (k, &idx) in wired.iter().enumerate() {
            let pill = Rect::new(cr.x + 24 + k as i32 * 118, cr.y + 66, 108, 30);
            if pill.contains(x, y) {
                self.sel_iface = idx;
                self.fill_fields();
                self.focus = Field::None;
                self.notice.clear();
                return;
            }
        }
        // режим DHCP / вручную
        let (rdhcp, rmanual) = Self::net_mode_rects(cr);
        if rdhcp.contains(x, y) {
            self.static_mode = false;
            self.notice.clear();
            return;
        }
        if rmanual.contains(x, y) {
            self.static_mode = true;
            self.notice.clear();
            return;
        }
        // поля ввода
        for (fid, r) in Self::net_field_rects(cr) {
            if r.contains(x, y) {
                self.focus = fid;
                return;
            }
        }
        // кнопки
        let (primary, refresh) = Self::net_btn_rects(cr);
        if primary.contains(x, y) {
            self.apply_action();
            return;
        }
        if refresh.contains(x, y) {
            self.refresh_net(true);
            self.notice = "Параметры обновлены".to_string();
            self.notice_ok = true;
            self.focus = Field::None;
            return;
        }
        if Self::net_ping_rect(cr).contains(x, y) {
            let gw = self
                .ifaces
                .get(self.sel_iface)
                .map(|i| i.gw.clone())
                .unwrap_or_default();
            let (ok, msg) = net::check_internet(&gw);
            crate::klog(&format!("network check: {}", msg));
            self.notice = msg;
            self.notice_ok = ok;
            self.focus = Field::None;
            return;
        }
        self.focus = Field::None;
    }

    fn click_wifi(&mut self, x: i32, y: i32, cr: Rect) {
        if self.wifi_iface().is_none() {
            self.focus = Field::None;
            return;
        }
        if Self::wifi_show_rect(cr).contains(x, y) {
            self.wifi_show_pass = !self.wifi_show_pass;
            return;
        }
        if Self::wifi_scan_rect(cr).contains(x, y) {
            self.scan_wifi();
            return;
        }
        if Self::wifi_disc_rect(cr).contains(x, y) {
            self.disconnect_wifi();
            return;
        }
        let visible = Self::wifi_visible_rows(cr);
        for i in 0..self.networks.len().min(visible) {
            if Self::wifi_row_rect(cr, i).contains(x, y) {
                let n = self.networks[i].clone();
                // При выборе другой сети старый (возможно, неверный) пароль
                // очищается, чтобы не смешиваться с новым вводом.
                if self.wifi_ssid != n.ssid {
                    self.wifi_pass.clear();
                }
                self.wifi_ssid = n.ssid.clone();
                self.wifi_sel = Some(i);
                self.focus = if n.secured { Field::WifiPass } else { Field::None };
                self.notice.clear();
                return;
            }
        }
        let (r_ssid, r_pass, r_conn) = Self::wifi_field_rects(cr);
        if r_ssid.contains(x, y) {
            self.focus = Field::WifiSsid;
            return;
        }
        if r_pass.contains(x, y) {
            self.focus = Field::WifiPass;
            return;
        }
        if r_conn.contains(x, y) {
            self.connect_wifi();
            return;
        }
        self.focus = Field::None;
    }

    fn click_wallpaper(&mut self, x: i32, y: i32, cr: Rect) {
        for (idx, card) in Self::wp_card_rects(cr).iter().enumerate() {
            if card.contains(x, y) {
                self.current_wallpaper = idx;
                self.wallpaper_request = Some(idx);
                self.notice = format!("Обои «{}» применены", WALLPAPERS[idx].name);
                self.notice_ok = true;
                self.focus = Field::None;
                return;
            }
        }
        self.focus = Field::None;
    }

    pub fn on_key(&mut self, ev: &KeyEvent, _area: Rect, _fonts: &Fonts) {
        match ev.code {
            KEY_ESC => {
                self.focus = Field::None;
                return;
            }
            KEY_TAB => {
                let list = self.visible_fields();
                if list.is_empty() {
                    return;
                }
                let pos = list.iter().position(|f| *f == self.focus);
                let next = match pos {
                    Some(p) => list[(p + 1) % list.len()],
                    None => list[0],
                };
                self.focus = next;
                return;
            }
            KEY_ENTER => {
                if self.tab == 0 {
                    self.apply_action();
                } else if self.tab == 1 {
                    self.connect_wifi();
                }
                return;
            }
            _ => {}
        }
        let field = self.focus;
        if field == Field::None || ev.ctrl || ev.alt {
            return;
        }
        let allowed = |ch: char| match field {
            Field::Ip | Field::Mask | Field::Gw | Field::Dns => {
                ch.is_ascii_digit() || ch == '.' || ch == ',' || ch == ' ' || ch == '/'
            }
            Field::WifiSsid | Field::WifiPass => !ch.is_control(),
            Field::None => false,
        };
        let target = match field {
            Field::Ip => &mut self.f_ip,
            Field::Mask => &mut self.f_mask,
            Field::Gw => &mut self.f_gw,
            Field::Dns => &mut self.f_dns,
            Field::WifiSsid => &mut self.wifi_ssid,
            Field::WifiPass => &mut self.wifi_pass,
            Field::None => return,
        };
        match ev.code {
            KEY_BACKSPACE => {
                target.pop();
            }
            _ => {
                if let Some(ch) = ev.ch {
                    if allowed(ch) && target.chars().count() < 100 {
                        target.push(ch);
                    }
                }
            }
        }
    }

    // ------------------------------------------------------------ отрисовка --

    pub fn draw(
        &self,
        c: &mut Canvas,
        fonts: &Fonts,
        area: Rect,
        mouse: Option<(i32, i32)>,
        blink: bool,
    ) {
        if area.w < 420 || area.h < 300 {
            return;
        }
        c.fill_rect_clip(area.x, area.y, area.w, area.h, SURFACE, area);
        let sidebar = Rect::new(area.x, area.y, SIDEBAR_W, area.h);
        c.fill_rect_clip(sidebar.x, sidebar.y, sidebar.w, sidebar.h, PANEL_DARK, area);
        c.fill_rect_clip(sidebar.right() - 1, sidebar.y, 1, sidebar.h, BORDER_SOFT, area);
        fonts.f13b.draw_clip(
            c,
            sidebar.x + 18,
            sidebar.y + 16,
            "НАСТРОЙКИ",
            TEXT_MUTE,
            Some(sidebar),
        );
        for (i, name) in Self::tabs().iter().enumerate() {
            let r = Self::tab_rect(area, i);
            let active = self.tab == i;
            let hovered = matches!(mouse, Some((mx, my)) if r.contains(mx, my));
            if active {
                c.round_rect_a_clip(r, 9.0, ACCENT_SOFT, 1.0, sidebar);
            } else if hovered {
                c.round_rect_a_clip(r, 9.0, SURFACE_2, 0.75, sidebar);
            }
            let dot = match i {
                0 => MINT,
                1 => ACCENT,
                _ => AMBER,
            };
            c.circle(
                (r.x + 18) as f32,
                (r.y + r.h / 2) as f32,
                5.0,
                if active { dot } else { TEXT_MUTE },
            );
            fonts.f15.draw_clip(
                c,
                r.x + 34,
                r.y + (r.h - fonts.f15.line_height) / 2,
                name,
                if active { TEXT } else { TEXT_DIM },
                Some(r),
            );
        }
        let foot = ui::fit_text(&fonts.f13, "Lumen · Сеть · Wi-Fi · Обои", sidebar.w - 30);
        fonts.f13.draw_clip(
            c,
            sidebar.x + 18,
            sidebar.bottom() - 28,
            &foot,
            TEXT_MUTE,
            Some(sidebar),
        );
        let cr = Self::content_rect(area);
        match self.tab {
            0 => self.draw_net(c, fonts, cr, mouse, blink),
            1 => self.draw_wifi(c, fonts, cr, mouse, blink),
            _ => self.draw_wallpaper(c, fonts, cr, mouse),
        }
    }

    fn draw_net(
        &self,
        c: &mut Canvas,
        fonts: &Fonts,
        cr: Rect,
        mouse: Option<(i32, i32)>,
        blink: bool,
    ) {
        fonts
            .f17b
            .draw_clip(c, cr.x + 24, cr.y + 16, "Сеть", TEXT, Some(cr));
        fonts.f13.draw_clip(
            c,
            cr.x + 24,
            cr.y + 44,
            "Проводные интерфейсы: DHCP или адрес вручную (IP, маска, шлюз, DNS)",
            TEXT_DIM,
            Some(cr),
        );
        // кнопки интерфейсов
        let wired = self.wired_indexes();
        if wired.is_empty() {
            fonts.f13.draw_clip(
                c,
                cr.x + 24,
                cr.y + 74,
                "Проводные интерфейсы не найдены",
                AMBER,
                Some(cr),
            );
        }
        for (k, &idx) in wired.iter().enumerate() {
            let pill = Rect::new(cr.x + 24 + k as i32 * 118, cr.y + 66, 108, 30);
            let active = idx == self.sel_iface;
            let hovered = matches!(mouse, Some((mx, my)) if pill.contains(mx, my));
            c.round_rect(
                pill,
                9.0,
                if active {
                    SURFACE_3
                } else if hovered {
                    SURFACE_2
                } else {
                    FIELD
                },
            );
            c.round_rect_stroke(
                pill,
                9.0,
                if active { ACCENT } else { BORDER_SOFT },
                1.0,
            );
            let name = &self.ifaces[idx].name;
            let tw = fonts.f13b.text_width(name);
            fonts.f13b.draw_clip(
                c,
                pill.x + (pill.w - tw) / 2,
                pill.y + (pill.h - fonts.f13b.line_height) / 2,
                name,
                if active { TEXT } else { TEXT_DIM },
                Some(pill),
            );
        }
        // карточка состояния
        let card = Self::net_card(cr);
        c.round_rect_a_clip(card, 14.0, SURFACE_2, 0.9, cr);
        c.round_rect_stroke(card, 14.0, BORDER_SOFT, 1.0);
        let dns = net::read_dns();
        let iface = self.ifaces.get(self.sel_iface);
        let mut rows: Vec<(&str, String)> = Vec::new();
        if let Some(i) = iface {
            if i.wireless {
                rows.push(("Интерфейс", format!("{} · Wi-Fi", i.name)));
            } else {
                let link = if i.carrier { "линк есть" } else { "нет линка" };
                rows.push(("Интерфейс", format!("{} · {}", i.name, link)));
            }
            rows.push((
                "IP-адрес",
                if i.ip.is_empty() {
                    "не назначен".to_string()
                } else {
                    i.ip.clone()
                },
            ));
            rows.push((
                "Маска",
                if i.mask.is_empty() {
                    "—".to_string()
                } else {
                    i.mask.clone()
                },
            ));
            rows.push((
                "Шлюз",
                if i.gw.is_empty() {
                    "—".to_string()
                } else {
                    i.gw.clone()
                },
            ));
            rows.push((
                "DNS",
                if dns.is_empty() {
                    "—".to_string()
                } else {
                    dns.clone()
                },
            ));
            rows.push((
                "MAC",
                if i.mac.is_empty() {
                    "—".to_string()
                } else {
                    i.mac.clone()
                },
            ));
        } else {
            rows.push(("Интерфейс", "нет данных".to_string()));
        }
        for (k, (label, value)) in rows.iter().enumerate() {
            let ry = card.y + 14 + k as i32 * 22;
            fonts
                .f13
                .draw_clip(c, card.x + 16, ry, label, TEXT_MUTE, Some(card));
            let shown = ui::fit_text(&fonts.f15, value, card.w - 146);
            fonts
                .f15
                .draw_clip(c, card.x + 128, ry - 1, &shown, TEXT, Some(card));
        }
        // режим
        let (rdhcp, rmanual) = Self::net_mode_rects(cr);
        let h_dhcp = matches!(mouse, Some((mx, my)) if rdhcp.contains(mx, my));
        let h_man = matches!(mouse, Some((mx, my)) if rmanual.contains(mx, my));
        ui::button(
            c,
            &fonts.f13b,
            rdhcp,
            "DHCP",
            if !self.static_mode {
                ui::Btn::Primary
            } else {
                ui::Btn::Ghost
            },
            h_dhcp,
            true,
        );
        ui::button(
            c,
            &fonts.f13b,
            rmanual,
            "Вручную",
            if self.static_mode {
                ui::Btn::Primary
            } else {
                ui::Btn::Ghost
            },
            h_man,
            true,
        );
        // поля ввода
        let top = card.bottom() + 14 + 44;
        let rects = Self::net_field_rects(cr);
        let labels = ["IP-адрес", "Маска", "Шлюз", "DNS"];
        let placeholders = [
            "например 192.168.1.50",
            "255.255.255.0 или 24",
            "например 192.168.1.1",
            "например 8.8.8.8",
        ];
        let values: [&String; 4] = [&self.f_ip, &self.f_mask, &self.f_gw, &self.f_dns];
        let _ = top;
        for (k, (fid, r)) in rects.iter().enumerate() {
            fonts.f13.draw_clip(
                c,
                r.x,
                r.y - 20,
                labels[k],
                TEXT_DIM,
                Some(cr),
            );
            ui::input_field(
                c,
                fonts,
                *r,
                values[k],
                self.focus == *fid,
                blink,
                placeholders[k],
            );
        }
        // кнопки
        let (primary, refresh) = Self::net_btn_rects(cr);
        let hp = matches!(mouse, Some((mx, my)) if primary.contains(mx, my));
        let hr = matches!(mouse, Some((mx, my)) if refresh.contains(mx, my));
        let label = if self.static_mode {
            "Применить адрес"
        } else {
            "Получить по DHCP"
        };
        ui::button(c, &fonts.f15b, primary, label, ui::Btn::Primary, hp, true);
        ui::button(
            c,
            &fonts.f15b,
            refresh,
            "Обновить",
            ui::Btn::Ghost,
            hr,
            true,
        );
        let ping = Self::net_ping_rect(cr);
        let hping = matches!(mouse, Some((mx, my)) if ping.contains(mx, my));
        ui::button(
            c,
            &fonts.f15b,
            ping,
            "Проверить связь",
            ui::Btn::Ghost,
            hping,
            true,
        );
        // сообщение
        if !self.notice.is_empty() {
            let shown = ui::fit_text(&fonts.f13, &self.notice, cr.w - 48);
            fonts.f13.draw_clip(
                c,
                cr.x + 24,
                primary.bottom() + 12,
                &shown,
                if self.notice_ok { MINT } else { AMBER },
                Some(cr),
            );
        }
    }

    fn draw_wifi(
        &self,
        c: &mut Canvas,
        fonts: &Fonts,
        cr: Rect,
        mouse: Option<(i32, i32)>,
        blink: bool,
    ) {
        fonts
            .f17b
            .draw_clip(c, cr.x + 24, cr.y + 16, "Wi-Fi", TEXT, Some(cr));
        fonts.f13.draw_clip(
            c,
            cr.x + 24,
            cr.y + 44,
            "Беспроводные сети: сканирование (iw) и подключение (wpa_supplicant + DHCP)",
            TEXT_DIM,
            Some(cr),
        );
        let Some(wif) = self.wifi_iface() else {
            let card = Rect::new(cr.x + 24, cr.y + 96, cr.w - 48, 170);
            c.round_rect_a_clip(card, 14.0, SURFACE_2, 0.9, cr);
            c.round_rect_stroke(card, 14.0, BORDER_SOFT, 1.0);
            fonts.f15b.draw_clip(
                c,
                card.x + 18,
                card.y + 16,
                "Wi-Fi-адаптер не найден",
                AMBER,
                Some(card),
            );
            let lines = [
                "В виртуальной машине (VMware, VirtualBox, QEMU) Wi-Fi-устройства нет —",
                "раздел работает на физическом компьютере с Wi-Fi-картой (wlan0).",
                "Драйверы Wi-Fi, wpa_supplicant, iw и прошивки распространённых карт",
                "уже включены в образ: адаптер появится автоматически.",
            ];
            for (k, line) in lines.iter().enumerate() {
                fonts.f13.draw_clip(
                    c,
                    card.x + 18,
                    card.y + 50 + k as i32 * 24,
                    line,
                    TEXT_DIM,
                    Some(card),
                );
            }
            if !self.notice.is_empty() {
                let shown = ui::fit_text(&fonts.f13, &self.notice, cr.w - 48);
                fonts.f13.draw_clip(
                    c,
                    cr.x + 24,
                    cr.y + 286,
                    &shown,
                    if self.notice_ok { MINT } else { AMBER },
                    Some(cr),
                );
            }
            return;
        };
        let state = if wif.state.is_empty() { "—" } else { &wif.state };
        let ip_txt = if wif.ip.is_empty() { "нет IP" } else { &wif.ip };
        let summary = format!("Интерфейс: {} · {} · {}", wif.name, state, ip_txt);
        fonts
            .f15
            .draw_clip(c, cr.x + 24, cr.y + 68, &summary, TEXT_DIM, Some(cr));
        let bscan = Self::wifi_scan_rect(cr);
        let bdisc = Self::wifi_disc_rect(cr);
        let hs = matches!(mouse, Some((mx, my)) if bscan.contains(mx, my));
        let hd = matches!(mouse, Some((mx, my)) if bdisc.contains(mx, my));
        ui::button(
            c,
            &fonts.f15b,
            bscan,
            "Сканировать сети",
            ui::Btn::Primary,
            hs,
            true,
        );
        ui::button(c, &fonts.f15b, bdisc, "Отключиться", ui::Btn::Ghost, hd, true);
        let visible = Self::wifi_visible_rows(cr);
        if self.networks.is_empty() {
            fonts.f13.draw_clip(
                c,
                cr.x + 24,
                cr.y + 156,
                "Нажмите «Сканировать сети», чтобы найти доступные Wi-Fi сети",
                TEXT_MUTE,
                Some(cr),
            );
        }
        for i in 0..self.networks.len().min(visible) {
            let n = &self.networks[i];
            let row = Self::wifi_row_rect(cr, i);
            let selected = self.wifi_sel == Some(i);
            let hovered = matches!(mouse, Some((mx, my)) if row.contains(mx, my));
            if selected {
                c.round_rect_a_clip(row, 9.0, ACCENT_SOFT, 1.0, cr);
            } else if hovered {
                c.round_rect_a_clip(row, 9.0, SURFACE_2, 0.75, cr);
            }
            let name = ui::fit_text(&fonts.f15, &n.ssid, row.w - 220);
            fonts.f15.draw_clip(
                c,
                row.x + 12,
                row.y + (row.h - fonts.f15.line_height) / 2,
                &name,
                TEXT,
                Some(row),
            );
            let sec = if n.secured { "защищена" } else { "открыта" };
            fonts.f13.draw_right(
                c,
                row.right() - 92,
                row.y + (row.h - fonts.f13.line_height) / 2,
                sec,
                if n.secured { AMBER } else { MINT },
                row,
            );
            let sig = format!("{} дБм", n.signal);
            fonts.f13.draw_right(
                c,
                row.right() - 12,
                row.y + (row.h - fonts.f13.line_height) / 2,
                &sig,
                TEXT_DIM,
                row,
            );
        }
        // поля SSID / пароль / кнопка
        let (r_ssid, r_pass, r_conn) = Self::wifi_field_rects(cr);
        fonts.f13.draw_clip(
            c,
            r_ssid.x,
            r_ssid.y - 20,
            "Сеть (SSID)",
            TEXT_DIM,
            Some(cr),
        );
        fonts.f13.draw_clip(
            c,
            r_pass.x,
            r_pass.y - 20,
            "Пароль",
            TEXT_DIM,
            Some(cr),
        );
        let bshow = Self::wifi_show_rect(cr);
        let hshow = matches!(mouse, Some((mx, my)) if bshow.contains(mx, my));
        ui::button(
            c,
            &fonts.f13,
            bshow,
            if self.wifi_show_pass { "Скрыть" } else { "Показать" },
            ui::Btn::Ghost,
            hshow,
            true,
        );
        ui::input_field(
            c,
            fonts,
            r_ssid,
            &self.wifi_ssid,
            self.focus == Field::WifiSsid,
            blink,
            "имя сети",
        );
        let pass_shown = if self.wifi_show_pass {
            self.wifi_pass.clone()
        } else {
            "*".repeat(self.wifi_pass.chars().count())
        };
        ui::input_field(
            c,
            fonts,
            r_pass,
            &pass_shown,
            self.focus == Field::WifiPass,
            blink,
            "пароль WPA2",
        );
        let hc = matches!(mouse, Some((mx, my)) if r_conn.contains(mx, my));
        ui::button(
            c,
            &fonts.f15b,
            r_conn,
            "Подключиться",
            ui::Btn::Primary,
            hc,
            true,
        );
        if !self.notice.is_empty() {
            let color = if self.notice_ok { MINT } else { AMBER };
            if self.notice_ok {
                let shown = ui::fit_text(&fonts.f13, &self.notice, cr.w - 48);
                fonts.f13.draw_clip(c, cr.x + 24, cr.y + cr.h - 26, &shown, color, Some(cr));
            } else {
                let lines = wrap_notice(&fonts.f13, &self.notice, cr.w - 48, 2);
                let y0 = cr.y + cr.h - 46;
                for (k, line) in lines.iter().enumerate() {
                    fonts.f13
                        .draw_clip(c, cr.x + 24, y0 + k as i32 * 18, line, color, Some(cr));
                }
            }
        }
    }

    fn draw_wallpaper(&self, c: &mut Canvas, fonts: &Fonts, cr: Rect, mouse: Option<(i32, i32)>) {
        fonts
            .f17b
            .draw_clip(c, cr.x + 24, cr.y + 16, "Обои", TEXT, Some(cr));
        fonts.f13.draw_clip(
            c,
            cr.x + 24,
            cr.y + 44,
            "Выберите фон рабочего стола — применится сразу",
            TEXT_DIM,
            Some(cr),
        );
        let cards = Self::wp_card_rects(cr);
        for (idx, card) in cards.iter().enumerate() {
            let wp = &WALLPAPERS[idx];
            let selected = idx == self.current_wallpaper;
            let hovered = matches!(mouse, Some((mx, my)) if card.contains(mx, my));
            c.round_rect(
                *card,
                12.0,
                if hovered { SURFACE_3 } else { SURFACE_2 },
            );
            c.round_rect_stroke(
                *card,
                12.0,
                if selected {
                    ACCENT
                } else if hovered {
                    ACCENT_DIM
                } else {
                    BORDER_SOFT
                },
                if selected { 2.0 } else { 1.0 },
            );
            let pv = Rect::new(card.x + 6, card.y + 6, card.w - 12, card.h - 44);
            let ph = pv.h.max(1);
            for yy in 0..pv.h {
                let t = yy as f32 / (ph - 1).max(1) as f32;
                let col = lerp_color(wp.bg0, wp.bg1, t);
                c.fill_rect_clip(pv.x, pv.y + yy, pv.w, 1, col, pv);
            }
            for &(gx, gy, gr, gcol, ga) in wp.glows {
                let cx = pv.x as f32 + pv.w as f32 * gx;
                let cy = pv.y as f32 + pv.h as f32 * gy;
                let rr = (pv.w as f32 * gr * 0.28).max(5.0);
                let base = lerp_color(wp.bg0, wp.bg1, gy.clamp(0.0, 1.0));
                let tint = lerp_color(base, gcol, (ga * 1.15).clamp(0.0, 0.62));
                // кружок обрезаем по области превью
                if cy - rr < pv.bottom() as f32 && cy + rr > pv.y as f32 {
                    c.circle(cx, cy, rr, tint);
                }
            }
            // рамка превью
            c.round_rect_stroke(pv, 8.0, BORDER_SOFT, 1.0);
            fonts.f15b.draw_clip(
                c,
                card.x + 12,
                card.y + card.h - 28,
                wp.name,
                TEXT,
                Some(*card),
            );
            if selected {
                fonts.f13b.draw_right(
                    c,
                    card.right() - 12,
                    card.y + card.h - 26,
                    "выбрано",
                    MINT,
                    *card,
                );
            }
        }
        let note = if self.notice.is_empty() {
            "Изменения применяются сразу. После перезагрузки обои сбрасываются.".to_string()
        } else {
            self.notice.clone()
        };
        let shown = ui::fit_text(&fonts.f13, &note, cr.w - 48);
        fonts.f13.draw_clip(
            c,
            cr.x + 24,
            cr.y + cr.h - 34,
            &shown,
            if self.notice.is_empty() {
                TEXT_MUTE
            } else if self.notice_ok {
                MINT
            } else {
                AMBER
            },
            Some(cr),
        );
    }
}
