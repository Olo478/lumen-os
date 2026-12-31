//! Браузер Lumen: реальная загрузка http/https через curl (в фоновом потоке),
//! собственный HTML-рендерер (заголовки, абзацы, списки, ссылки, разделители, код),
//! встроенные страницы «lumen://start/guide/compat», file://, история и прокрутка.

use std::process::Command;
use std::sync::mpsc::{self, Receiver, TryRecvError};
use std::time::Instant;

use lumen_ui::{Canvas, Font, Rect};

use crate::fonts::Fonts;
use crate::icons;
use crate::keys::*;
use crate::theme::*;
use crate::ui;

const BAR_H: i32 = 56;
const PAGE_PAD_X: i32 = 28;
const PAGE_PAD_Y: i32 = 20;
const CURL: &str = "/usr/bin/curl";

#[derive(Clone, Debug)]
pub struct Run {
    pub text: String,
    pub href: Option<String>,
}

#[derive(Clone, Debug)]
pub enum Block {
    H1(String),
    H2(String),
    H3(String),
    P(Vec<Run>),
    Li(Vec<Run>),
    Quote(Vec<Run>),
    Hr,
    Code(String),
    /// Таблица: строки и ячейки (первая строка — заголовок).
    Table(Vec<Vec<String>>),
    /// Canvas-холст, нарисованный скриптом (canvas 2D или WebGL).
    Canvas { id: String, w: i32, h: i32 },
}

#[derive(Debug)]
struct FetchResult {
    status: u16,
    content_type: String,
    final_url: String,
    body: String,
    error: Option<String>,
}

fn escape_html(s: &str) -> String {
    s.replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
        .replace('"', "&quot;")
}

/// Загрузка страницы через curl: тело + HTTP-код, Content-Type и итоговый URL
/// (после редиректов). Ограничения: 25 секунд, 5 МБ, только http/https.
fn fetch_url(url: &str) -> FetchResult {
    let marker = "\n__LUMEN_META_7f3a__\t";
    let fmt = format!("{marker}%{{http_code}}\t%{{content_type}}\t%{{url_effective}}");
    let run_curl = || {
        Command::new(CURL)
            .args([
                "-sS",
                "-L",
                "--max-time",
                "25",
                "--max-filesize",
                "5000000",
                "--compressed",
                "-A",
                "Mozilla/5.0 (X11; Linux x86_64) LumenBrowser/1.0",
                "--proto",
                "=http,https",
                "-w",
                &fmt,
                url,
            ])
            .env("PATH", "/usr/local/bin:/usr/bin:/bin")
            .env("HOME", "/home/user")
            .output()
    };
    let mut out = run_curl();
    if let Ok(o) = &out {
        if !o.status.success() && matches!(o.status.code(), Some(35) | Some(60)) {
            // «certificate is not yet valid» / «expired»: обычно виноваты сбитые
            // часы (RTC). Синхронизируем время и один раз повторяем запрос.
            if crate::timesync::sync(true, Some(url)) {
                out = run_curl();
            }
        }
    }
    match out {
        Err(e) => FetchResult {
            status: 0,
            content_type: String::new(),
            final_url: url.to_string(),
            body: String::new(),
            error: Some(format!("curl не запустился: {}", e)),
        },
        Ok(o) => {
            let stdout = String::from_utf8_lossy(&o.stdout).to_string();
            let stderr_raw = String::from_utf8_lossy(&o.stderr).trim().to_string();
            if !o.status.success() {
                let code = o.status.code().unwrap_or(-1);
                let hint = match code {
                    6 => " — DNS-имя не найдено; проверьте DNS в «Настройки → Сеть»",
                    7 => " — не удалось подключиться к серверу",
                    28 => " — истекло время ожидания (25 с)",
                    35 | 60 => " — ошибка TLS/сертификата (проверьте дату и время)",
                    63 => " — страница больше 5 МБ",
                    _ => "",
                };
                let first_line = stderr_raw.lines().next().unwrap_or("").to_string();
                let msg = if first_line.is_empty() {
                    format!("curl: код выхода {}{}", code, hint)
                } else {
                    format!("{}{}", first_line, hint)
                };
                return FetchResult {
                    status: 0,
                    content_type: String::new(),
                    final_url: url.to_string(),
                    body: String::new(),
                    error: Some(msg),
                };
            }
            let (body, meta) = match stdout.rfind(marker) {
                Some(pos) => (
                    stdout[..pos].to_string(),
                    stdout[pos + marker.len()..].trim().to_string(),
                ),
                None => (stdout.clone(), String::new()),
            };
            let mut parts = meta.splitn(3, '\t');
            let status = parts
                .next()
                .and_then(|s| s.trim().parse::<u16>().ok())
                .unwrap_or(200);
            let content_type = parts.next().unwrap_or("").trim().to_string();
            let final_url = parts.next().unwrap_or(url).trim().to_string();
            let body = if body.len() > 2_500_000 {
                let mut end = 2_500_000;
                while end > 0 && !body.is_char_boundary(end) {
                    end -= 1;
                }
                body[..end].to_string()
            } else {
                body
            };
            FetchResult {
                status,
                content_type,
                final_url: if final_url.is_empty() {
                    url.to_string()
                } else {
                    final_url
                },
                body,
                error: None,
            }
        }
    }
}

#[derive(Clone, Debug)]
pub struct Page {
    pub url: String,
    pub title: String,
    pub blocks: Vec<Block>,
    /// Прямоугольники ссылок в координатах страницы: (x, y, w, h, url).
    pub links: Vec<(i32, i32, i32, i32, String)>,
    pub height: i32,
}

fn is_punct(c: char) -> bool {
    matches!(c, '.' | ',' | ':' | ';' | '!' | '?' | ')' | '»' | '…' | '—' | '–')
}

fn decode_one_entity(ent: &str) -> Option<String> {
    if let Some(num) = ent.strip_prefix('#') {
        let code = if let Some(hex) = num.strip_prefix('x').or_else(|| num.strip_prefix('X')) {
            u32::from_str_radix(hex, 16).ok()?
        } else {
            num.parse::<u32>().ok()?
        };
        return char::from_u32(code).map(|c| c.to_string());
    }
    let s = match ent.to_ascii_lowercase().as_str() {
        "nbsp" | "thinsp" | "ensp" | "emsp" => " ",
        "amp" => "&",
        "lt" => "<",
        "gt" => ">",
        "quot" => "\"",
        "apos" => "'",
        "mdash" => "—",
        "ndash" => "–",
        "laquo" => "«",
        "raquo" => "»",
        "hellip" => "…",
        "copy" => "©",
        "reg" => "®",
        "trade" => "™",
        "deg" => "°",
        "euro" => "€",
        "times" => "×",
        "bull" | "middot" => "·",
        "lsquo" => "‘",
        "rsquo" => "’",
        "ldquo" => "“",
        "rdquo" => "”",
        "rarr" => "→",
        "larr" => "←",
        "uarr" => "↑",
        "darr" => "↓",
        "shy" => "",
        _ => return None,
    };
    Some(s.to_string())
}

fn decode_entities(s: &str) -> String {
    if !s.contains('&') {
        return s.to_string();
    }
    let mut out = String::with_capacity(s.len());
    let mut i = 0usize;
    while i < s.len() {
        let ch = s[i..].chars().next().unwrap();
        if ch == '&' {
            if let Some(semi) = s[i..].find(';') {
                if semi > 1 && semi <= 12 {
                    if let Some(d) = decode_one_entity(&s[i + 1..i + semi]) {
                        out.push_str(&d);
                        i += semi + 1;
                        continue;
                    }
                }
            }
        }
        out.push(ch);
        i += ch.len_utf8();
    }
    out
}

/// Разбор атрибутов тега: точное имя атрибута (без ложных совпадений вроде data-href).
fn attr(tag: &str, name: &str) -> Option<String> {
    let bytes = tag.as_bytes();
    let n = tag.len();
    let mut i = 0usize;
    while i < n && !bytes[i].is_ascii_whitespace() && bytes[i] != b'/' {
        i += 1;
    }
    while i < n {
        while i < n && (bytes[i].is_ascii_whitespace() || bytes[i] == b'/') {
            i += 1;
        }
        if i >= n {
            break;
        }
        let ns = i;
        while i < n
            && !bytes[i].is_ascii_whitespace()
            && bytes[i] != b'='
            && bytes[i] != b'/'
        {
            i += 1;
        }
        let aname = &tag[ns..i];
        while i < n && bytes[i].is_ascii_whitespace() {
            i += 1;
        }
        let mut val = String::new();
        if i < n && bytes[i] == b'=' {
            i += 1;
            while i < n && bytes[i].is_ascii_whitespace() {
                i += 1;
            }
            if i < n && (bytes[i] == b'"' || bytes[i] == b'\'') {
                let q = bytes[i];
                i += 1;
                let vs = i;
                while i < n && bytes[i] != q {
                    i += 1;
                }
                val = tag[vs..i.min(n)].to_string();
                if i < n {
                    i += 1;
                }
            } else {
                let vs = i;
                while i < n && !bytes[i].is_ascii_whitespace() {
                    i += 1;
                }
                val = tag[vs..i].to_string();
            }
        }
        if aname.eq_ignore_ascii_case(name) {
            return Some(val);
        }
        if i == ns {
            i += 1;
        }
    }
    None
}

/// Абсолютный адрес относительно текущего (корректно для http/https и file://).
pub fn resolve_url(base: &str, href: &str) -> String {
    let href = href.trim();
    if href.is_empty() {
        return base.to_string();
    }
    let lower = href.to_lowercase();
    if lower.starts_with("http://")
        || lower.starts_with("https://")
        || lower.starts_with("lumen://")
        || lower.starts_with("file://")
        || lower.starts_with("js:")
    {
        return href.to_string();
    }
    if lower.starts_with("javascript:")
        || lower.starts_with("mailto:")
        || lower.starts_with("data:")
        || lower.starts_with("tel:")
    {
        return String::new();
    }
    if href.starts_with('#') {
        let b = base.split('#').next().unwrap_or(base);
        return format!("{}{}", b, href);
    }
    if href.starts_with("//") {
        if let Some(pos) = base.find("://") {
            return format!("{}:{}", &base[..pos], href);
        }
        return format!("https:{}", href);
    }
    if base.starts_with("http://") || base.starts_with("https://") {
        let (scheme, rest) = match base.split_once("://") {
            Some(v) => v,
            None => ("https", base),
        };
        let authority_end = rest.find('/').unwrap_or(rest.len());
        let authority = &rest[..authority_end];
        let path_and_more = &rest[authority_end..];
        let path_only = path_and_more.split('#').next().unwrap_or(path_and_more);
        let path_only = path_only.split('?').next().unwrap_or(path_only);
        if href.starts_with('/') {
            return format!("{}://{}{}", scheme, authority, href);
        }
        if href.starts_with('?') {
            return format!("{}://{}{}{}", scheme, authority, path_only, href);
        }
        let dir = match path_only.rfind('/') {
            Some(p) => &path_only[..p + 1],
            None => "/",
        };
        return format!("{}://{}{}{}", scheme, authority, dir, href);
    }
    if href.starts_with('/') {
        return format!("file://{}", href);
    }
    let trimmed = base.split('#').next().unwrap_or(base);
    let trimmed = trimmed.split('?').next().unwrap_or(trimmed);
    let dir = match trimmed.rfind('/') {
        Some(p) => &trimmed[..p + 1],
        None => return format!("{}/{}", trimmed, href),
    };
    format!("{}{}", dir, href)
}

pub fn normalize_url(input: &str) -> String {
    let s = input.trim();
    if s.is_empty() {
        return "lumen://start".to_string();
    }
    if s.starts_with("lumen://")
        || s.starts_with("http://")
        || s.starts_with("https://")
        || s.starts_with("file://")
    {
        return s.to_string();
    }
    if s.starts_with('/') {
        return format!("file://{}", s);
    }
    if s.starts_with("lumen:") {
        return format!("lumen://{}", s.trim_start_matches("lumen:").trim_start_matches('/'));
    }
    format!("https://{}", s)
}

// ------------------------------------------------------------- HTML parser ---
struct Builder {
    blocks: Vec<Block>,
    cur: Vec<Run>,
    cur_kind: u8, // 0 — параграф, 1 — пункт списка, 2 — цитата
    href: Option<String>,
    code: Option<String>,
    skip: Option<String>,
    title: String,
    table: Option<Vec<Vec<String>>>,
}

impl Builder {
    fn new() -> Builder {
        Builder {
            blocks: Vec::new(),
            cur: Vec::new(),
            cur_kind: 0,
            href: None,
            code: None,
            skip: None,
            title: String::new(),
            table: None,
        }
    }

    fn flush(&mut self) {
        if self.cur.is_empty() {
            return;
        }
        let runs = std::mem::take(&mut self.cur);
        match self.cur_kind {
            1 => self.blocks.push(Block::Li(runs)),
            2 => self.blocks.push(Block::Quote(runs)),
            _ => self.blocks.push(Block::P(runs)),
        }
    }

    fn push_word(&mut self, w: String) {
        let link = self.href.clone();
        self.cur.push(Run { text: w, href: link });
    }

    fn push_text(&mut self, text: &str) {
        if let Some(code) = self.code.as_mut() {
            code.push_str(text);
            return;
        }
        for raw in text.split_whitespace() {
            // ссылка в текстовом виде: [url|подпись]
            if raw.starts_with('[') && raw.ends_with(']') && raw.len() > 2 {
                let inner = &raw[1..raw.len() - 1];
                if let Some((href, label)) = inner.split_once('|') {
                    let url = resolve_url_placeholder(href.trim());
                    for part in label.split_whitespace() {
                        self.cur.push(Run {
                            text: part.to_string(),
                            href: Some(url.clone()),
                        });
                    }
                    continue;
                }
            }
            let mut w = raw.to_string();
            let mut tail = String::new();
            while let Some(ch) = w.chars().last() {
                if is_punct(ch) && w.chars().count() > 1 {
                    tail.insert(0, ch);
                    w.pop();
                } else {
                    break;
                }
            }
            if !tail.is_empty() {
                w.push_str(&tail);
            }
            self.push_word(w);
        }
    }

    fn push_heading(&mut self, text: &str, lvl: u8) {
        let text = text.trim().to_string();
        if text.is_empty() {
            return;
        }
        match lvl {
            1 => self.blocks.push(Block::H1(text)),
            2 => self.blocks.push(Block::H2(text)),
            _ => self.blocks.push(Block::H3(text)),
        }
    }

    fn parse(&mut self, html: &str, base_url: &str) {
        let b = html.as_bytes();
        let n = b.len();
        let mut i = 0usize;
        let mut in_title = false;
        let mut heading: Option<(String, u8)> = None;
        while i < n {
            if b[i] == b'<' {
                // комментарии <!-- ... -->
                if html[i..].starts_with("<!--") {
                    if let Some(end) = html[i + 4..].find("-->") {
                        i = i + 4 + end + 3;
                    } else {
                        i = n;
                    }
                    continue;
                }
                let mut j = i + 1;
                while j < n && b[j] != b'>' {
                    j += 1;
                }
                let tag = String::from_utf8_lossy(&b[i + 1..j.min(n)]).to_string();
                let t = tag.trim().to_lowercase();
                let closing = t.starts_with('/');
                let name = t
                    .trim_start_matches('/')
                    .split(|c: char| c.is_whitespace() || c == '/')
                    .next()
                    .unwrap_or("")
                    .to_string();
                i = j + 1;
                if let Some(skip_tag) = self.skip.clone() {
                    if closing && name == skip_tag {
                        self.skip = None;
                    }
                    continue;
                }
                // Таблицы: собираем строки и ячейки, затем рисуем сеткой.
                if self.table.is_some() || name == "table" {
                    match name.as_str() {
                        "table" => {
                            if closing {
                                let rows = self.table.take().unwrap_or_default();
                                if !rows.is_empty() {
                                    self.blocks.push(Block::Table(rows));
                                }
                            } else {
                                self.flush();
                                self.table = Some(Vec::new());
                            }
                        }
                        "tr" => {
                            if !closing {
                                if let Some(rows) = self.table.as_mut() {
                                    rows.push(Vec::new());
                                }
                            }
                        }
                        "td" | "th" => {
                            if !closing {
                                if let Some(rows) = self.table.as_mut() {
                                    if rows.is_empty() {
                                        rows.push(Vec::new());
                                    }
                                    rows.last_mut().unwrap().push(String::new());
                                }
                            }
                        }
                        _ => {}
                    }
                    continue;
                }
                match name.as_str() {
                    "canvas" => {
                        self.flush();
                        if !closing {
                            let id = decode_entities(&attr(&tag, "id").unwrap_or_default());
                            let w = attr(&tag, "width")
                                .and_then(|s| s.trim().parse::<i32>().ok())
                                .unwrap_or(300)
                                .clamp(16, 1200);
                            let h = attr(&tag, "height")
                                .and_then(|s| s.trim().parse::<i32>().ok())
                                .unwrap_or(150)
                                .clamp(16, 900);
                            self.blocks.push(Block::Canvas { id: id.trim().to_string(), w, h });
                        }
                    }
                    "script" | "style" | "noscript" | "template" | "svg" | "iframe" => {
                        if !closing && !t.ends_with("/>") {
                            self.skip = Some(name);
                        }
                    }
                    "title" => {
                        self.flush();
                        in_title = !closing;
                    }
                    "h1" | "h2" | "h3" | "h4" | "h5" | "h6" => {
                        self.flush();
                        if closing {
                            if let Some((text, lvl)) = heading.take() {
                                self.push_heading(&text, lvl);
                            }
                        } else {
                            if let Some((text, l2)) = heading.take() {
                                self.push_heading(&text, l2);
                            }
                            let lvl = match name.as_str() {
                                "h1" => 1,
                                "h2" => 2,
                                _ => 3,
                            };
                            heading = Some((String::new(), lvl));
                        }
                    }
                    "li" => {
                        self.flush();
                        if !closing {
                            self.cur_kind = 1;
                        } else if self.cur_kind == 1 {
                            self.cur_kind = 0;
                        }
                    }
                    "blockquote" => {
                        self.flush();
                        self.cur_kind = if closing { 0 } else { 2 };
                    }
                    "a" => {
                        if closing {
                            self.href = None;
                        } else {
                            let raw = attr(&tag, "href").unwrap_or_default();
                            let raw = decode_entities(&raw);
                            let raw = raw.trim().to_string();
                            if raw.is_empty() {
                                self.href = None;
                            } else {
                                let resolved = resolve_url(base_url, &raw);
                                self.href = if resolved.is_empty() {
                                    None
                                } else {
                                    Some(resolved)
                                };
                            }
                        }
                    }
                    "img" => {
                        if !closing {
                            if let Some(alt) = attr(&tag, "alt") {
                                let alt = decode_entities(&alt);
                                let alt = alt.trim();
                                if !alt.is_empty() {
                                    self.push_text(&format!("[{}]", alt));
                                }
                            }
                        }
                    }
                    "p" | "div" | "br" | "section" | "article" | "header" | "footer"
                    | "main" | "aside" | "nav" | "figure" | "figcaption" | "form"
                    | "fieldset" | "table" | "tr" | "td" | "th" | "dt" | "dd" | "ul"
                    | "ol" | "center" => {
                        self.flush();
                    }
                    "hr" => {
                        self.flush();
                        self.blocks.push(Block::Hr);
                    }
                    "pre" => {
                        self.flush();
                        if closing {
                            if let Some(code) = self.code.take() {
                                self.blocks.push(Block::Code(
                                    code.trim_end_matches('\n').to_string(),
                                ));
                            }
                        } else {
                            self.code = Some(String::new());
                        }
                    }
                    _ => {}
                }
                continue;
            }
            let mut j = i;
            while j < n && b[j] != b'<' {
                j += 1;
            }
            if self.skip.is_some() {
                i = j;
                continue;
            }
            let text = decode_entities(&String::from_utf8_lossy(&b[i..j]));
            if let Some(rows) = self.table.as_mut() {
                if let Some(row) = rows.last_mut() {
                    if let Some(cell) = row.last_mut() {
                        let t = text.split_whitespace().collect::<Vec<_>>().join(" ");
                        if !t.is_empty() {
                            if !cell.is_empty() {
                                cell.push(' ');
                            }
                            cell.push_str(&t);
                        }
                    }
                }
                i = j;
                continue;
            }
            if in_title {
                self.title.push_str(text.trim());
            } else if let Some((h, _)) = heading.as_mut() {
                h.push_str(&text);
            } else if let Some(code) = self.code.as_mut() {
                code.push_str(&text);
            } else {
                self.push_text(&text);
            }
            i = j;
        }
        if let Some((text, lvl)) = heading.take() {
            self.push_heading(&text, lvl);
        }
        self.flush();
    }
}

fn resolve_url_placeholder(href: &str) -> String {
    let h = href.trim();
    if h.starts_with("lumen://")
        || h.starts_with("http://")
        || h.starts_with("https://")
        || h.starts_with("file://")
    {
        h.to_string()
    } else if h.starts_with('/') {
        format!("file://{}", h)
    } else {
        h.to_string()
    }
}

// ------------------------------------------------------------------ layout ---
fn wrap_runs(runs: &[Run], avail: i32, font: &Font) -> Vec<Vec<(usize, usize, i32, i32)>> {
    let avail = avail.max(40);
    let sp = font.text_width(" ");
    let mut lines: Vec<Vec<(usize, usize, i32, i32)>> = vec![Vec::new()];
    let mut cw = 0i32;
    for (ri, run) in runs.iter().enumerate() {
        for (wi, word) in run.text.split_whitespace().enumerate() {
            let ww = font.text_width(word);
            if cw > 0 && cw + sp + ww > avail {
                lines.push(Vec::new());
                cw = 0;
            }
            let x = if cw == 0 { 0 } else { cw + sp };
            lines.last_mut().unwrap().push((ri, wi, x, ww));
            cw = x + ww;
        }
    }
    if lines.len() == 1 && lines[0].is_empty() {
        lines.clear();
    }
    lines
}

pub fn layout(html: &str, url: &str, fonts: &Fonts, width: i32) -> Page {
    let mut b = Builder::new();
    b.parse(html, url);
    let text_w = (width - PAGE_PAD_X * 2).max(80);
    let mut links: Vec<(i32, i32, i32, i32, String)> = Vec::new();
    let mut y = PAGE_PAD_Y;
    for blk in &b.blocks {
        match blk {
            Block::H1(_) => y += fonts.f30b.line_height + 6,
            Block::H2(_) => y += fonts.f22b.line_height + 6,
            Block::H3(_) => y += fonts.f17b.line_height + 6,
            Block::Hr => y += 16,
            Block::Code(t) => {
                let lines = ((text_w - 20) / 8).max(10) as usize;
                let n = t.chars().count();
                let nl = ((n + lines - 1) / lines).max(1) as i32;
                y += nl * 20 + 28;
            }
            Block::Table(rows) => {
                y += rows.len() as i32 * 26 + 14;
            }
            Block::Canvas { w: _w, h, .. } => {
                y += (*h).clamp(16, 700) + 14;
            }
            Block::P(runs) | Block::Li(runs) | Block::Quote(runs) => {
                let kind = match blk {
                    Block::P(_) => 0,
                    Block::Li(_) => 1,
                    _ => 2,
                };
                let indent = if kind == 1 {
                    22
                } else if kind == 2 {
                    16
                } else {
                    0
                };
                let lines = wrap_runs(runs, text_w - indent, &fonts.f15);
                let lh = fonts.f15.line_height;
                for (li, line) in lines.iter().enumerate() {
                    let ly = y + li as i32 * lh;
                    for &(ri, wi, xrel, ww) in line {
                        if let Some(href) = &runs[ri].href {
                            links.push((PAGE_PAD_X + indent + xrel, ly, ww, lh, href.clone()));
                        }
                    }
                }
                y += lines.len().max(1) as i32 * lh;
                y += match kind {
                    0 => 10,
                    1 => 6,
                    _ => 8,
                };
            }
        }
    }
    Page {
        url: url.to_string(),
        title: if b.title.is_empty() {
            "Lumen Браузер".to_string()
        } else {
            b.title.clone()
        },
        blocks: b.blocks,
        links,
        height: y + PAGE_PAD_Y,
    }
}

pub fn builtin_page(url: &str) -> Option<&'static str> {
    let u = url.trim_start_matches("lumen://");
    match u {
        "" | "start" | "start/" | "home" => Some(START_PAGE),
        "guide" | "guide/" => Some(GUIDE_PAGE),
        "compat" | "compat/" => Some(COMPAT_PAGE),
        "js" | "js/" => Some(JS_PAGE),
        "webgl" | "webgl/" => Some(WEBGL_PAGE),
        "ts" | "ts/" => Some(TS_PAGE),
        _ => None,
    }
}

// ------------------------------------------------------------------ app ------
pub struct BrowserApp {
    pub url: String,
    pub input: String,
    pub input_focus: bool,
    input_select: bool,
    pub can_back: bool,
    pub can_forward: bool,
    pub history: Vec<String>,
    pub hist_idx: usize,
    pub scroll: i32,
    /// Целевая прокрутка: колесо/клавиши меняют её, а `scroll` плавно догоняет в poll().
    scroll_target: i32,
    pub page: Option<Page>,
    last_w: i32,
    last_h: i32,
    pub notice: String,
    raw_html: String,
    pub caret_on: bool,
    loading: bool,
    fetch_rx: Option<Receiver<FetchResult>>,
    last_scroll_step: Instant,
    /// Веб-рантайм страницы: DOM, JS, canvas 2D и WebGL.
    web: Option<crate::apps::webjs::WebRt>,
}

impl BrowserApp {
    pub fn new() -> BrowserApp {
        let mut app = BrowserApp {
            url: "lumen://start".to_string(),
            input: "lumen://start".to_string(),
            input_focus: false,
            input_select: false,
            can_back: false,
            can_forward: false,
            history: Vec::new(),
            hist_idx: 0,
            scroll: 0,
            scroll_target: 0,
            page: None,
            last_w: 0,
            last_h: 0,
            notice: String::new(),
            raw_html: String::new(),
            caret_on: true,
            loading: false,
            fetch_rx: None,
            last_scroll_step: Instant::now(),
            web: None,
        };
        app.go("lumen://start", true);
        app
    }

    /// Запускает веб-рантайм на текущем raw_html: DOM, скрипты, canvas.
    fn reset_dom(&mut self) {
        let mut rt = crate::apps::webjs::WebRt::new(&self.url);
        rt.load(&self.raw_html);
        self.raw_html = rt.serialize();
        if !rt.notice.is_empty() {
            self.notice = rt.notice.clone();
        }
        self.web = Some(rt);
        self.page = None;
    }

    pub fn title(&self) -> String {
        self.page
            .as_ref()
            .map(|p| p.title.clone())
            .unwrap_or_else(|| "Браузер".to_string())
    }

    pub fn go(&mut self, url: &str, push: bool) {
        let u = normalize_url(url);
        // Отменяем прежнюю фоновую загрузку (её результат будет проигнорирован).
        self.fetch_rx = None;
        self.loading = false;
        self.url = u.clone();
        self.input = u.clone();
        self.scroll = 0;
        self.scroll_target = 0;
        self.notice.clear();
        self.input_focus = false;
        self.input_select = false;
        if push {
            self.history.truncate(self.hist_idx + 1);
            self.history.push(u.clone());
            self.hist_idx = self.history.len() - 1;
        } else if let Some(h) = self.history.get_mut(self.hist_idx) {
            *h = u.clone();
        }
        self.can_back = self.hist_idx > 0;
        self.can_forward = self.hist_idx + 1 < self.history.len();
        if let Some(html) = builtin_page(&u) {
            self.raw_html = html.to_string();
            self.reset_dom();
        } else if let Some(path) = u.strip_prefix("file://") {
            match std::fs::read_to_string(path) {
                Ok(s) => {
                    self.raw_html = s;
                    self.reset_dom();
                }
                Err(e) => {
                    self.raw_html = format!(
                        "<h1>Файл не открыт</h1><p>{}</p><p>{}</p>",
                        path, e
                    );
                    self.notice = format!("Ошибка чтения {}", path);
                    self.web = None;
                }
            }
        } else if u.starts_with("http://") || u.starts_with("https://") {
            self.web = None;
            self.start_fetch(&u);
        } else {
            self.web = None;
            self.raw_html = format!(
                "<h1>Неизвестный адрес</h1><p>Браузер открывает http://, https://, file:// и lumen:// — адрес <b>{}</b> не поддерживается.</p><p><a href=\"lumen://start\">Домашняя страница</a></p>",
                escape_html(&u)
            );
            self.notice = "Неизвестная схема адреса".to_string();
        }
        self.page = None;
    }

    /// Запуск загрузки http/https в фоновом потоке (curl), чтобы UI не подвисал.
    fn start_fetch(&mut self, url: &str) {
        let (tx, rx) = mpsc::channel();
        let u = url.to_string();
        std::thread::spawn(move || {
            // Паника в загрузке не должна обрывать поток без результата (иначе
            // браузер показывал «Поток загрузки завершился неожиданно»):
            // перехватываем её и возвращаем как обычную ошибку страницы.
            let res = match std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| fetch_url(&u)))
            {
                Ok(r) => r,
                Err(e) => {
                    let msg = if let Some(s) = e.downcast_ref::<&str>() {
                        (*s).to_string()
                    } else if let Some(s) = e.downcast_ref::<String>() {
                        s.clone()
                    } else {
                        "неизвестная ошибка".to_string()
                    };
                    crate::klog(&format!("browser: паника потока загрузки: {}", msg));
                    FetchResult {
                        status: 0,
                        content_type: String::new(),
                        final_url: u.clone(),
                        body: String::new(),
                        error: Some(format!("внутренняя ошибка загрузки: {}", msg)),
                    }
                }
            };
            let _ = tx.send(res);
        });
        self.fetch_rx = Some(rx);
        self.loading = true;
        self.raw_html = format!(
            "<h1>Загрузка…</h1><p>Открывается <b>{}</b></p><p>Ожидание ответа сервера (до 25 секунд)…</p>",
            escape_html(url)
        );
        self.notice = format!("Загрузка {}", url);
        self.page = None;
    }

    /// Плавная прокрутка: экспоненциальное приближение к цели с ограничением
    /// скорости, чтобы страница ехала «как масло» и мягко останавливалась.
    fn smooth_scroll_step(&mut self) -> bool {
        let now = Instant::now();
        let dt = now.duration_since(self.last_scroll_step).as_secs_f32().clamp(0.0, 0.05);
        self.last_scroll_step = now;
        if self.scroll == self.scroll_target {
            return false;
        }
        let diff = self.scroll_target - self.scroll;
        // экспоненциальное сглаживание: за кадр 16 мс проходит ~32% остатка
        let k = 1.0 - (-dt * 22.0).exp();
        let mut step = (diff as f32 * k).round() as i32;
        if step == 0 {
            step = diff.signum();
        }
        // максимум 1100 px/с (≈18 px за кадр) — страница не «прыгает»
        let max_step = ((dt * 1100.0).ceil() as i32).max(1);
        step = step.clamp(-max_step, max_step);
        self.scroll += step;
        if (self.scroll_target - self.scroll).abs() <= 1 {
            self.scroll = self.scroll_target;
        }
        true
    }

    /// Проверка готовности фоновой загрузки, шаг плавной прокрутки и тик веб-рантайма.
    pub fn poll(&mut self) -> bool {
        let mut moved = self.smooth_scroll_step();
        // Веб-рантайм: таймеры, requestAnimationFrame, обновление DOM.
        let mut web_html: Option<String> = None;
        let mut web_notice: Option<String> = None;
        if let Some(rt) = self.web.as_mut() {
            let now = rt.now_ms();
            if rt.tick(now) {
                moved = true;
            }
            if rt.dom.dirty {
                rt.dom.dirty = false;
                web_html = Some(rt.serialize());
            }
            if !rt.notice.is_empty() {
                web_notice = Some(rt.notice.clone());
            }
        }
        if let Some(h) = web_html {
            self.raw_html = h;
            self.page = None;
        }
        if let Some(n) = web_notice {
            if self.notice != n {
                self.notice = n;
            }
        }
        let res = {
            let Some(rx) = self.fetch_rx.as_ref() else {
                return moved;
            };
            match rx.try_recv() {
                Ok(r) => r,
                Err(TryRecvError::Empty) => return moved,
                Err(TryRecvError::Disconnected) => {
                    self.fetch_rx = None;
                    self.loading = false;
                    self.web = None;
                    self.raw_html =
                        "<h1>Ошибка загрузки</h1><p>Поток загрузки завершился неожиданно.</p>"
                            .to_string();
                    self.notice = "Ошибка загрузки".to_string();
                    self.page = None;
                    return true;
                }
            }
        };
        self.fetch_rx = None;
        self.loading = false;
        self.apply_fetch(res);
        moved = true;
        moved
    }

    fn apply_fetch(&mut self, res: FetchResult) {
        if let Some(err) = res.error {
            let u = escape_html(&self.url);
            self.raw_html = format!(
                "<h1>Не удалось открыть страницу</h1><p><b>{}</b></p><p>{}</p><p>Проверьте подключение к сети в приложении «Настройки → Сеть» (DHCP или адрес вручную) и кнопку «Проверить связь».</p><p><a href=\"{}\">Повторить</a> · <a href=\"lumen://start\">Домашняя страница</a></p>",
                u,
                escape_html(&err),
                u
            );
            self.notice = format!("Ошибка: {}", err);
            self.web = None;
            self.page = None;
            return;
        }
        if (res.final_url.starts_with("http://") || res.final_url.starts_with("https://"))
            && res.final_url != self.url
        {
            self.url = res.final_url.clone();
            self.input = res.final_url.clone();
            if let Some(h) = self.history.get_mut(self.hist_idx) {
                *h = res.final_url.clone();
            }
        }
        let ct = res.content_type.to_lowercase();
        let looks_html = res.body.trim_start().starts_with('<');
        let is_plain = ct.starts_with("text/plain") || ct.starts_with("application/json") || ct.contains("xml");
        let is_html = ct.starts_with("text/html") || ct.starts_with("application/xhtml") || ct.is_empty() || looks_html;
        if is_html && !is_plain {
            self.raw_html = res.body;
            self.page = None;
            if res.status >= 400 {
                self.notice = format!("HTTP {} · {}", res.status, res.final_url);
            } else {
                self.notice.clear();
            }
            self.reset_dom();
            if res.status >= 400 {
                self.notice = format!("HTTP {} · {}", res.status, res.final_url);
            }
            return;
        }
        self.web = None;
        self.raw_html = if is_plain {
            format!(
                "<h1>{}</h1><pre>{}</pre>",
                escape_html(&res.final_url),
                escape_html(&res.body)
            )
        } else {
            format!(
                "<h1>Формат не поддерживается</h1><p>Сервер вернул <b>{}</b> для <b>{}</b>.</p><p>Браузер отображает только HTML и текстовые страницы.</p><p><a href=\"{}\">Повторить</a> · <a href=\"lumen://start\">Домашняя страница</a></p>",
                escape_html(&res.content_type),
                escape_html(&res.final_url),
                escape_html(&res.final_url)
            )
        };
        self.page = None;
        if res.status >= 400 {
            self.notice = format!("HTTP {} · {}", res.status, res.final_url);
        } else {
            self.notice.clear();
        }
    }

    pub fn open_file(&mut self, path: &str, push: bool) {
        let url = format!("file://{}", path);
        self.go(&url, push);
    }

    pub fn back(&mut self) {
        if self.hist_idx > 0 {
            self.hist_idx -= 1;
            let u = self.history[self.hist_idx].clone();
            self.go(&u, false);
        }
    }

    pub fn forward(&mut self) {
        if self.hist_idx + 1 < self.history.len() {
            self.hist_idx += 1;
            let u = self.history[self.hist_idx].clone();
            self.go(&u, false);
        }
    }

    pub fn reload(&mut self) {
        let u = self.url.clone();
        self.go(&u, false);
    }

    fn btn_back(area: Rect) -> Rect {
        Rect::new(area.x + 14, area.y + 12, 32, 32)
    }
    fn btn_forward(area: Rect) -> Rect {
        Rect::new(area.x + 50, area.y + 12, 32, 32)
    }
    fn btn_reload(area: Rect) -> Rect {
        Rect::new(area.x + 86, area.y + 12, 32, 32)
    }
    fn addr_rect(area: Rect) -> Rect {
        Rect::new(area.x + 128, area.y + 11, area.w - 128 - 16, 36)
    }
    fn view_rect(area: Rect) -> Rect {
        Rect::new(area.x, area.y + BAR_H, area.w, area.h - BAR_H)
    }

    fn ensure_layout(&mut self, fonts: &Fonts, view: Rect) {
        if self.page.is_none() || self.last_w != view.w || self.last_h != view.h {
            self.page = Some(layout(&self.raw_html, &self.url, fonts, view.w));
            self.last_w = view.w;
            self.last_h = view.h;
        }
    }

    fn max_scroll(&self, view: Rect) -> i32 {
        match &self.page {
            Some(p) => (p.height - view.h).max(0),
            None => 0,
        }
    }

    pub fn on_click(&mut self, x: i32, y: i32, area: Rect, _fonts: &Fonts) {
        if Self::btn_back(area).contains(x, y) {
            self.back();
            return;
        }
        if Self::btn_forward(area).contains(x, y) {
            self.forward();
            return;
        }
        if Self::btn_reload(area).contains(x, y) {
            self.reload();
            return;
        }
        let addr = Self::addr_rect(area);
        if addr.contains(x, y) {
            self.input_focus = true;
            self.caret_on = true;
            self.input_select = true;
            return;
        }
        self.input_focus = false;
        self.input_select = false;
        let view = Self::view_rect(area);
        if !view.contains(x, y) {
            return;
        }
        let py = y - view.y + self.scroll;
        let px = x - view.x;
        let mut target: Option<String> = None;
        if let Some(page) = &self.page {
            for (lx, ly, lw, lh, url) in &page.links {
                if px >= *lx - 2 && px <= lx + lw + 2 && py >= ly - 2 && py <= ly + lh + 2 {
                    target = Some(url.clone());
                    break;
                }
            }
        }
        if let Some(url) = target {
            if let Some(id) = url.strip_prefix("js:") {
                if let Ok(node) = id.trim().parse::<usize>() {
                    self.click_js_node(node);
                }
            } else {
                self.go(&url, true);
            }
        }
    }

    /// Клик по элементу DOM (кнопка, ссылка javascript:, чекбокс): обработчики и перерисовка.
    fn click_js_node(&mut self, node: usize) {
        let mut html: Option<String> = None;
        let mut notice: Option<String> = None;
        if let Some(rt) = self.web.as_mut() {
            rt.click_node(node);
            html = Some(rt.serialize());
            if !rt.notice.is_empty() {
                notice = Some(rt.notice.clone());
            }
        }
        if let Some(h) = html {
            self.raw_html = h;
        }
        if let Some(n) = notice {
            if self.notice != n {
                self.notice = n;
            }
        }
        self.page = None;
    }

    pub fn on_key(&mut self, ev: &KeyEvent, _area: Rect) {
        if self.input_focus {
            match ev.code {
                KEY_ESC => {
                    self.input_focus = false;
                    self.input_select = false;
                    self.input = self.url.clone();
                }
                KEY_ENTER => {
                    self.input_select = false;
                    let url = self.input.trim().to_string();
                    if !url.is_empty() {
                        self.go(&url, true);
                    }
                }
                KEY_BACKSPACE | KEY_DELETE => {
                    if self.input_select {
                        self.input.clear();
                        self.input_select = false;
                    } else {
                        self.input.pop();
                    }
                }
                _ => {
                    if !ev.ctrl && !ev.alt {
                        if let Some(ch) = ev.ch {
                            if !ch.is_control() {
                                if self.input_select {
                                    self.input.clear();
                                    self.input_select = false;
                                }
                                self.input.push(ch);
                            }
                        }
                    }
                }
            }
            return;
        }
        if ev.ctrl {
            if ev.code == KEY_L {
                self.input_focus = true;
                self.caret_on = true;
                self.input_select = true;
                self.input = self.url.clone();
            } else if ev.code == KEY_R {
                self.reload();
            }
            return;
        }
        if ev.alt {
            if ev.code == KEY_LEFT {
                self.back();
            } else if ev.code == KEY_RIGHT {
                self.forward();
            }
            return;
        }
        match ev.code {
            KEY_BACKSPACE => self.back(),
            KEY_PAGEUP => self.scroll_target = self.scroll_target.saturating_sub(320).max(0),
            KEY_PAGEDOWN => self.scroll_target += 320,
            KEY_UP => self.scroll_target = self.scroll_target.saturating_sub(70).max(0),
            KEY_DOWN => self.scroll_target += 70,
            KEY_HOME => self.scroll_target = 0,
            _ => {}
        }
    }

    pub fn on_wheel(&mut self, delta: i32, _area: Rect) {
        if delta > 0 {
            self.scroll_target = self.scroll_target.saturating_sub(72).max(0);
        } else if delta < 0 {
            self.scroll_target += 72;
        }
    }

    pub fn draw(&mut self, c: &mut Canvas, fonts: &Fonts, area: Rect, mouse: Option<(i32, i32)>) {
        if area.w < 300 || area.h < 150 {
            return;
        }
        let hov = |r: Rect| matches!(mouse, Some((mx, my)) if r.contains(mx, my));
        // --- панель навигации ---
        c.fill_rect_clip(area.x, area.y, area.w, BAR_H, PANEL_DARK, area);
        c.fill_rect_clip(area.x, area.y + BAR_H - 1, area.w, 1, BORDER_SOFT, area);
        let bb = Self::btn_back(area);
        let bf = Self::btn_forward(area);
        let bl = Self::btn_reload(area);
        let btns = [
            (bb, self.can_back, hov(bb), 0u8),
            (bf, self.can_forward, hov(bf), 1),
            (bl, true, hov(bl), 2),
        ];
        for (r, enabled, hover, kind) in btns {
            if hover && enabled {
                c.round_rect_a_clip(r, 9.0, SURFACE_2, 0.9, area);
            }
            let col = if enabled {
                if hover { TEXT } else { TEXT_DIM }
            } else {
                TEXT_MUTE
            };
            let (cx, cy) = (r.x as f32 + 16.0, r.y as f32 + 16.0);
            match kind {
                0 => icons::back_arrow(c, cx, cy, 15.0, col),
                1 => icons::forward_arrow(c, cx, cy, 15.0, col),
                _ => icons::reload_icon(c, cx, cy, 15.0, col),
            }
        }
        let addr = Self::addr_rect(area);
        c.round_rect_a_clip(addr, 10.0, FIELD, 1.0, area);
        c.round_rect_stroke_a(
            addr,
            10.0,
            if self.input_focus { ACCENT } else { BORDER },
            1.0,
            1.0,
        );
        let dot_col = if self.input_focus { ACCENT } else { TEXT_MUTE };
        c.circle(addr.x as f32 + 18.0, addr.y as f32 + 18.0, 7.0, dot_col);
        c.circle(addr.x as f32 + 18.0, addr.y as f32 + 18.0, 2.5, FIELD);
        let inner = Rect::new(addr.x + 34, addr.y + 1, addr.w - 44, addr.h - 2);
        let ty = addr.y + (addr.h - fonts.f15.line_height) / 2;
        if self.input.is_empty() {
            fonts.f15.draw_clip(
                c,
                inner.x,
                ty,
                "Введите адрес (lumen://start)",
                TEXT_MUTE,
                Some(inner),
            );
        } else {
            let shown = ui::fit_left(&fonts.f15, &self.input, inner.w - 8);
            let sel = self.input_focus && self.input_select;
            if sel {
                let tw = fonts.f15.text_width(&shown);
                let sw = (tw + 6).min(inner.w);
                c.fill_rect(inner.x - 3, addr.y + 7, sw, addr.h - 14, 0x2B4C7E);
            }
            fonts.f15.draw_clip(c, inner.x, ty, &shown, TEXT, Some(inner));
            if self.input_focus && self.caret_on && !sel {
                let w = fonts.f15.text_width(&shown);
                let x = inner.x + w + 2;
                if x < inner.right() - 2 {
                    c.fill_rect(x, addr.y + 8, 2, addr.h - 16, ACCENT);
                }
            }
        }

        let view = Self::view_rect(area);
        self.ensure_layout(fonts, view);
        let max_s = self.max_scroll(view);
        self.scroll = self.scroll.clamp(0, max_s);
        self.scroll_target = self.scroll_target.clamp(0, max_s);
        c.fill_rect_clip(view.x, view.y, view.w, view.h, 0x0F1626, view);
        let page = match self.page.take() {
            Some(p) => p,
            None => return,
        };
        let web = self.web.take();
        let text_w = (view.w - PAGE_PAD_X * 2).max(80);
        // ссылка под курсором (координаты страницы)
        let hover_link: Option<(i32, i32, i32, i32)> = match mouse {
            Some((mx, my)) if view.contains(mx, my) => {
                let px = mx - view.x;
                let py = my - view.y + self.scroll;
                page.links
                    .iter()
                    .find(|(lx, ly, lw, lh, _)| {
                        px >= *lx - 2 && px <= lx + lw + 2 && py >= ly - 2 && py <= ly + lh + 2
                    })
                    .map(|(x, y, w, h, _)| (*x, *y, *w, *h))
            }
            _ => None,
        };
        let mut y = view.y + PAGE_PAD_Y - self.scroll;
        let lh = fonts.f15.line_height;
        for blk in &page.blocks {
            match blk {
                Block::H1(t) => {
                    let sy = y;
                    if sy + fonts.f30b.line_height > view.y && sy < view.bottom() {
                        fonts
                            .f30b
                            .draw_clip(c, view.x + PAGE_PAD_X, sy, t, TEXT, Some(view));
                    }
                    y += fonts.f30b.line_height + 6;
                }
                Block::H2(t) => {
                    let sy = y;
                    if sy + fonts.f22b.line_height > view.y && sy < view.bottom() {
                        fonts
                            .f22b
                            .draw_clip(c, view.x + PAGE_PAD_X, sy, t, TEXT, Some(view));
                    }
                    y += fonts.f22b.line_height + 6;
                }
                Block::H3(t) => {
                    let sy = y;
                    if sy + fonts.f17b.line_height > view.y && sy < view.bottom() {
                        fonts
                            .f17b
                            .draw_clip(c, view.x + PAGE_PAD_X, sy, t, TEXT, Some(view));
                    }
                    y += fonts.f17b.line_height + 6;
                }
                Block::Hr => {
                    if y + 8 > view.y && y < view.bottom() {
                        c.fill_rect_clip(view.x + PAGE_PAD_X, y + 6, text_w, 1, BORDER_SOFT, view);
                    }
                    y += 16;
                }
                Block::Code(t) => {
                    let clipw = (text_w - 20).max(40);
                    let mut lines_draw: Vec<String> = Vec::new();
                    let mut line = String::new();
                    let mut cw = 0i32;
                    for ch in t.chars() {
                        let adv = fonts.f13.char_advance(ch);
                        if cw + adv > clipw && !line.is_empty() {
                            lines_draw.push(std::mem::take(&mut line));
                            cw = 0;
                        }
                        line.push(ch);
                        cw += adv;
                    }
                    if !line.is_empty() || lines_draw.is_empty() {
                        lines_draw.push(line);
                    }
                    let bh = lines_draw.len() as i32 * 20 + 20;
                    if y + bh > view.y && y < view.bottom() {
                        let r = Rect::new(view.x + PAGE_PAD_X, y, text_w, bh);
                        c.round_rect_a_clip(r, 10.0, 0x0A1020, 1.0, view);
                        c.round_rect_stroke_a(r, 10.0, BORDER_SOFT, 1.0, 1.0);
                        let clip = Rect::new(r.x + 10, r.y + 8, r.w - 20, r.h - 16);
                        for (i, l) in lines_draw.iter().enumerate() {
                            fonts.f13.draw_clip(
                                c,
                                clip.x,
                                clip.y + i as i32 * 20,
                                l,
                                MINT,
                                Some(clip),
                            );
                        }
                    }
                    y += bh + 8;
                }
                Block::Table(rows) => {
                    let ncols = rows.iter().map(|r| r.len()).max().unwrap_or(0);
                    let row_h = 26;
                    let nrows = rows.len() as i32;
                    let bh = nrows * row_h;
                    if ncols > 0 && y + bh > view.y && y < view.bottom() {
                        let avail = text_w.max(120);
                        let mut cols = vec![56i32; ncols];
                        for row in rows {
                            for (ci, cell) in row.iter().enumerate() {
                                let w = fonts.f13.text_width(cell) + 18;
                                if w > cols[ci] {
                                    cols[ci] = w;
                                }
                            }
                        }
                        let total: i32 = cols.iter().sum();
                        if total > avail {
                            for cw in cols.iter_mut() {
                                *cw = (*cw * avail / total).max(36);
                            }
                        }
                        let totw: i32 = cols.iter().sum::<i32>().min(avail);
                        for (ri, row) in rows.iter().enumerate() {
                            let ry = y + ri as i32 * row_h;
                            if ry + row_h <= view.y || ry >= view.bottom() {
                                continue;
                            }
                            if ri % 2 == 0 || ri == 0 {
                                let bg = if ri == 0 { 0x18243C } else { 0x121B2E };
                                c.fill_rect_clip(view.x + PAGE_PAD_X, ry, totw, row_h, bg, view);
                            }
                            let mut rx = view.x + PAGE_PAD_X;
                            for (ci, cell) in row.iter().enumerate() {
                                if ci >= ncols {
                                    break;
                                }
                                let cw = cols[ci];
                                let cell_clip = Rect::new(rx + 6, ry, (cw - 10).max(8), row_h);
                                let clip2 = Rect::new(cell_clip.x.max(view.x), cell_clip.y, cell_clip.w, cell_clip.h);
                                let shown = ui::fit_text(&fonts.f13, cell, cell_clip.w);
                                let colr = if ri == 0 { TEXT } else { TEXT_DIM };
                                fonts.f13.draw_clip(
                                    c,
                                    cell_clip.x,
                                    ry + (row_h - fonts.f13.line_height) / 2,
                                    &shown,
                                    colr,
                                    Some(clip2),
                                );
                                rx += cw;
                            }
                        }
                        for ri in 0..=nrows {
                            let ly = y + ri * row_h;
                            c.fill_rect_clip(view.x + PAGE_PAD_X, ly, totw, 1, BORDER_SOFT, view);
                        }
                    }
                    y += bh + 14;
                }
                Block::Canvas { id, w, h } => {
                    let dw = (*w).min(text_w).max(16);
                    let dh = (*h).clamp(16, 700);
                    let r = Rect::new(view.x + PAGE_PAD_X, y, dw, dh);
                    if r.bottom() > view.y && r.y < view.bottom() {
                        c.fill_rect_clip(r.x, r.y, r.w, r.h, 0x0A101C, view);
                        let mut drawn = false;
                        if let Some(rt) = &web {
                            if let Some((cw, ch, px)) = rt.canvas_pixels(&id) {
                                if cw > 0 && ch > 0 && !px.is_empty() {
                                    let ys = r.y.max(view.y);
                                    let ye = r.bottom().min(view.bottom());
                                    let xs = r.x.max(view.x);
                                    let xe = r.right().min(view.right() - 8);
                                    let cw_px = c.w;
                                    let cpx = &mut c.px;
                                    let count = cpx.len();
                                    for sy in ys..ye {
                                        let dy = ((sy - r.y) as f32 * ch as f32 / dh as f32) as i32;
                                        if dy < 0 || dy >= ch {
                                            continue;
                                        }
                                        for sx in xs..xe {
                                            let dx = ((sx - r.x) as f32 * cw as f32 / dw as f32) as i32;
                                            if dx < 0 || dx >= cw {
                                                continue;
                                            }
                                            let col = px[(dy * cw + dx) as usize] & 0xFFFFFF;
                                            let di = (sy * cw_px + sx) as usize;
                                            if di < count {
                                                cpx[di] = col;
                                            }
                                        }
                                    }
                                    drawn = true;
                                }
                            }
                        }
                        if !drawn {
                            fonts.f13.draw_clip(
                                c,
                                r.x + 10,
                                r.y + 10,
                                &format!("canvas «{}» — ещё не нарисован скриптом", id),
                                TEXT_MUTE,
                                Some(view),
                            );
                        }
                        c.fill_rect_clip(r.x, r.y, r.w, 1, BORDER, view);
                        c.fill_rect_clip(r.x, r.bottom() - 1, r.w, 1, BORDER, view);
                        c.fill_rect_clip(r.x, r.y, 1, r.h, BORDER, view);
                        c.fill_rect_clip(r.right() - 1, r.y, 1, r.h, BORDER, view);
                    }
                    y += dh + 14;
                }
                Block::P(runs) | Block::Li(runs) | Block::Quote(runs) => {
                    let kind = match blk {
                        Block::P(_) => 0,
                        Block::Li(_) => 1,
                        _ => 2,
                    };
                    let indent = if kind == 1 {
                        22
                    } else if kind == 2 {
                        16
                    } else {
                        0
                    };
                    let lines = wrap_runs(runs, text_w - indent, &fonts.f15);
                    let total_h = lines.len().max(1) as i32 * lh;
                    if kind == 1 {
                        let my = y + lh / 2;
                        if my > view.y - 4 && my < view.bottom() + 4 {
                            c.circle(
                                view.x as f32 + PAGE_PAD_X as f32 + 8.0,
                                my as f32,
                                3.0,
                                ACCENT,
                            );
                        }
                    }
                    if kind == 2 {
                        if y + total_h > view.y && y < view.bottom() {
                            c.fill_rect_clip(
                                view.x + PAGE_PAD_X,
                                y.max(view.y),
                                3,
                                (y + total_h - y.max(view.y)).min(view.bottom() - y.max(view.y)),
                                ACCENT_DIM,
                                view,
                            );
                        }
                    }
                    for (li, line) in lines.iter().enumerate() {
                        let sy = y + li as i32 * lh;
                        if sy + lh <= view.y || sy >= view.bottom() {
                            continue;
                        }
                        for &(ri, wi, xrel, ww) in line {
                            let word = runs[ri]
                                .text
                                .split_whitespace()
                                .nth(wi)
                                .unwrap_or("");
                            let sx = view.x + PAGE_PAD_X + indent + xrel;
                            if let Some(href) = &runs[ri].href {
                                let _ = href;
                                // проверяем попадание в подсвеченную ссылку
                                let px = sx - view.x;
                                let py = sy - view.y + self.scroll;
                                let is_hover = match hover_link {
                                    Some((hx, hy, hw, hh)) => {
                                        px >= hx - 2
                                            && px <= hx + hw + 2
                                            && py >= hy - 2
                                            && py <= hy + hh + 2
                                    }
                                    None => false,
                                };
                                let col = if is_hover { 0xA9C8FF } else { ACCENT };
                                fonts
                                    .f15
                                    .draw_clip(c, sx, sy, word, col, Some(view));
                                c.fill_rect_clip(sx, sy + lh - 2, ww, 1, col, view);
                            } else {
                                let col = if kind == 2 { TEXT_DIM } else { TEXT };
                                fonts
                                    .f15
                                    .draw_clip(c, sx, sy, word, col, Some(view));
                            }
                        }
                    }
                    y += total_h;
                    y += match kind {
                        0 => 10,
                        1 => 6,
                        _ => 8,
                    };
                }
            }
        }
        // полоса прокрутки
        let vh = page.height;
        if vh > view.h {
            let max_s = (vh - view.h).max(1);
            let track_x = view.right() - 8;
            let track_y = view.y + 4;
            let track_h = view.h - 8;
            c.fill_rect_clip(track_x, track_y, 4, track_h, BORDER_SOFT, view);
            let thumb_h = ((track_h as f32) * view.h as f32 / vh as f32).max(28.0) as i32;
            let thumb_y = track_y
                + ((track_h - thumb_h) as f32 * self.scroll.min(max_s) as f32 / max_s as f32) as i32;
            c.round_rect(Rect::new(track_x, thumb_y, 4, thumb_h), 2.0, ACCENT_DIM);
        }
        // статус-строка внизу
        let st_h = 26;
        let st = Rect::new(view.x, view.bottom() - st_h, view.w, st_h);
        c.fill_rect_clip(st.x, st.y, st.w, st.h, PANEL_DARK, view);
        c.fill_rect_clip(st.x, st.y, st.w, 1, BORDER_SOFT, view);
        let mut status = page.title.clone();
        if !page.url.is_empty() {
            status.push_str("  ·  ");
            status.push_str(&page.url);
        }
        if !self.notice.is_empty() {
            status = self.notice.clone();
        }
        let shown = ui::fit_text(&fonts.f13, &status, st.w - 24);
        fonts.f13.draw_clip(
            c,
            st.x + 12,
            st.y + (st_h - fonts.f13.line_height) / 2,
            &shown,
            if self.notice.is_empty() { TEXT_DIM } else { AMBER },
            Some(st),
        );
        self.page = Some(page);
        self.web = web;
    }
}

pub const START_PAGE: &str = r#"<html><head><title>Lumen — Домашняя страница</title></head><body>
<h1>Lumen Браузер</h1>
<p>Минималистичный встроенный браузер Lumen OS. Открывает сайты по http:// и https:// (загрузка через curl), встроенные страницы и HTML-файлы с диска.</p>
<p><a href="lumen://start">Домашняя</a> · <a href="lumen://guide">Руководство по вводу</a> · <a href="lumen://compat">Совместимость .deb и .exe</a></p>
<hr>
<h2>Что умеет</h2>
<ul>
<li>Адресная строка: нажмите на поле, введите адрес, Enter. Ссылки на странице кликабельны.</li>
<li>Кнопки Назад, Вперёд и Обновить; колесо мыши и стрелки прокручивают страницу.</li>
<li>Реальные сайты по http:// и https:// — с редиректами и HTTPS-сертификатами. Для сети откройте «Настройки → Сеть».</li>
<li>Локальные страницы: lumen://start, lumen://guide, lumen://compat, lumen://js, lumen://webgl, lumen://ts и file:///путь/файл.html</li>
<li>HTML: заголовки, абзацы, списки, цитаты, ссылки, таблицы, <b>canvas</b>, кнопки и элементы форм.</li>
<li>JavaScript: собственный интерпретатор (переменные, функции, стрелочные функции, циклы, массивы, объекты, DOM, таймеры, Math, JSON, canvas 2D, WebGL).</li>
<li>TypeScript: script type="text/typescript" — типы снимаются на лету (interface, type, enum, generics, as).</li>
</ul>
<h2>Демонстрации</h2>
<p><b><a href="lumen://js">JavaScript и canvas 2D</a></b> — кнопки, DOM, анимация на холсте.</p>
<p><b><a href="lumen://webgl">WebGL</a></b> — вращающийся треугольник: шейдеры, uniform mat4, растеризация.</p>
<p><b><a href="lumen://ts">TypeScript</a></b> — аннотации типов, interface, enum и canvas.</p>
<h2>Попробуйте</h2>
<p>Откройте <b><a href="https://example.com">https://example.com</a></b> или <b><a href="http://neverssl.com">http://neverssl.com</a></b>, затем нажмите <b><a href="lumen://guide">Руководство</a></b> и вернитесь кнопкой «Назад».</p>
<blockquote>Браузер — часть Lumen OS. Страницы рисуются собственным HTML-рендерером; CSS-вёрстка не поддерживается, JavaScript и TypeScript исполняются встроенным движком.</blockquote>
<hr>
<p>Lumen OS · минималистичная система на Rust</p>
</body></html>"#;

pub const GUIDE_PAGE: &str = r#"<html><head><title>Lumen — Руководство по вводу</title></head><body>
<h1>Руководство по вводу</h1>
<p>Оболочка работает без X11/Wayland: только /dev/fb0, evdev и собственный рендерер.</p>
<h2>Мышь</h2>
<ul>
<li>В VMware — vmmouse (абсолютные координаты), в QEMU — PS/2 (относительные).</li>
<li>Клик — левая кнопка; двойной клик — кнопка дважды за 700 мс.</li>
<li>Перетаскивание окна — за заголовок слева от кнопок.</li>
<li>Колесо прокручивает списки, файлы и страницы.</li>
</ul>
<h2>Клавиатура</h2>
<ul>
<li>Верхняя панель: РУ/EN — переключение раскладки.</li>
<li>Блокнот: Ctrl+S — сохранить, Ctrl+O — открыть, Ctrl+N — новый.</li>
<li>Диспетчер задач: стрелки — выбор, Delete — завершить процесс.</li>
<li>Браузер: Enter — перейти по адресу, Backspace — назад.</li>
</ul>
<p><a href="lumen://start">На главную</a> · <a href="lumen://compat">Совместимость .deb и .exe</a></p>
</body></html>"#;

pub const COMPAT_PAGE: &str = r#"<html><head><title>Lumen — Совместимость .deb и .exe</title></head><body>
<h1>Совместимость .deb и .exe</h1>
<h2>Пакеты .deb (Debian/Ubuntu)</h2>
<p>Двойной клик по .deb в Файлах открывает центр совместимости: пакет распаковывается и появляется в списке установленных, его можно запустить кнопкой «Запустить».</p>
<p>Поддерживаются deb-архивы с control.tar и data.tar в gzip или xz (распаковка через /bin/busybox). Скрипты и программы, собранные под musl (Alpine), запускаются напрямую; программы под glibc требуют библиотеку ld-linux, которой в минимальном образе нет.</p>
<h2>Программы .exe (Windows)</h2>
<ul>
<li>Центр совместимости читает PE-заголовок (MZ, PE, архитектура, подсистема) и показывает сведения о файле.</li>
<li>В образ встроен Wine 10.19 и виртуальный X-сервер Xvfb :99 — нажмите «Запустить в Wine», и Windows-программа откроется в окне Lumen.</li>
<li>Двойной клик по <b>Desktop/notepad.exe</b> в «Файлах» — демонстрация: штатный Блокнот Windows под Wine.</li>
</ul>
<p><a href="lumen://start">На главную</a> · <a href="lumen://guide">Руководство по вводу</a></p>
</body></html>"#;

pub const JS_PAGE: &str = r##"<html><head><title>Lumen — JavaScript и canvas 2D</title></head><body>
<h1>JavaScript в браузере Lumen</h1>
<p>Собственный интерпретатор JS: переменные, функции, циклы, объекты, массивы, DOM, таймеры, canvas 2D и WebGL. Нажмите кнопку — счётчик ниже изменится.</p>
<h2>Счётчик и DOM</h2>
<p>Нажатий: <b id="count">0</b> · <button id="btn" onclick="increment()">+1</button> · <button onclick="resetCounter()">Сброс</button></p>
<p id="clock">Таймер ещё не запускался</p>
<h2>Canvas 2D</h2>
<canvas id="c2d" width="360" height="200"></canvas>
<p>Квадрат движется по холсту, круг залит, треугольник обведён (fill и stroke).</p>
<h2>Таблица</h2>
<table>
<tr><th>Движок</th><th>Возможности</th></tr>
<tr><td>JavaScript</td><td>DOM, таймеры, canvas 2D, WebGL</td></tr>
<tr><td>TypeScript</td><td>снятие типов, interface, enum</td></tr>
</table>
<p><a href="lumen://webgl">Пример WebGL</a> · <a href="lumen://ts">Пример TypeScript</a></p>
<script>
var count = 0;
function increment() {
  count = count + 1;
  document.getElementById("count").textContent = String(count);
}
function resetCounter() {
  count = 0;
  document.getElementById("count").textContent = "0";
}
var angle = 0;
var startTime = Date.now();
function draw() {
  var c = document.getElementById("c2d");
  var ctx = c.getContext("2d");
  ctx.fillStyle = "#0c1322";
  ctx.fillRect(0, 0, 360, 200);
  angle = angle + 0.04;
  var x = 180 + 120 * Math.cos(angle) - 25;
  var y = 100 + 50 * Math.sin(angle * 2) - 25;
  ctx.fillStyle = "#6d9eff";
  ctx.fillRect(x, y, 50, 50);
  ctx.fillStyle = "#6fe3b0";
  ctx.beginPath();
  ctx.arc(80, 100, 34, 0, 6.283185);
  ctx.fill();
  ctx.strokeStyle = "#f0c36b";
  ctx.lineWidth = 3;
  ctx.beginPath();
  ctx.moveTo(260, 60);
  ctx.lineTo(320, 150);
  ctx.lineTo(220, 150);
  ctx.closePath();
  ctx.stroke();
  var sec = Math.floor((Date.now() - startTime) / 1000);
  document.getElementById("clock").textContent = "Анимация идёт: " + sec + " с";
  requestAnimationFrame(draw);
}
requestAnimationFrame(draw);
</script>
</body></html>"##;

pub const WEBGL_PAGE: &str = r##"<html><head><title>Lumen — WebGL</title></head><body>
<h1>WebGL: вращающийся треугольник</h1>
<p>Программный WebGL 1: вершинный и фрагментный шейдеры GLSL, uniform mat4, varying-цвет, растеризация на ЦП в canvas.</p>
<canvas id="gl" width="360" height="240"></canvas>
<p><a href="lumen://js">JavaScript и canvas 2D</a> · <a href="lumen://ts">TypeScript</a></p>
<script>
var canvas = document.getElementById("gl");
var gl = canvas.getContext("webgl");
var vsSource = "attribute vec3 aPos; uniform mat4 uRot; varying vec3 vColor; void main() { gl_Position = uRot * vec4(aPos, 1.0); vColor = aPos * 0.5 + 0.5; }";
var fsSource = "precision mediump float; varying vec3 vColor; void main() { gl_FragColor = vec4(vColor, 1.0); }";
function compile(type, src) {
  var sh = gl.createShader(type);
  gl.shaderSource(sh, src);
  gl.compileShader(sh);
  return sh;
}
var prog = gl.createProgram();
gl.attachShader(prog, compile(gl.VERTEX_SHADER, vsSource));
gl.attachShader(prog, compile(gl.FRAGMENT_SHADER, fsSource));
gl.linkProgram(prog);
gl.useProgram(prog);
var buf = gl.createBuffer();
gl.bindBuffer(gl.ARRAY_BUFFER, buf);
var verts = [0.0, 0.65, 0.0, -0.6, -0.5, 0.0, 0.6, -0.5, 0.0];
gl.bufferData(gl.ARRAY_BUFFER, new Float32Array(verts), gl.STATIC_DRAW);
var loc = gl.getAttribLocation(prog, "aPos");
gl.enableVertexAttribArray(loc);
gl.vertexAttribPointer(loc, 3, gl.FLOAT, false, 0, 0);
var uRot = gl.getUniformLocation(prog, "uRot");
var t = 0;
function frame() {
  t = t + 0.03;
  gl.viewport(0, 0, 360, 240);
  gl.clearColor(0.05, 0.08, 0.14, 1.0);
  gl.clear(gl.COLOR_BUFFER_BIT);
  var c = Math.cos(t);
  var s = Math.sin(t);
  var m = [c, s, 0, 0, -s, c, 0, 0, 0, 0, 1, 0, 0, 0, 0, 1];
  gl.uniformMatrix4fv(uRot, false, m);
  gl.drawArrays(gl.TRIANGLES, 0, 3);
  requestAnimationFrame(frame);
}
requestAnimationFrame(frame);
</script>
</body></html>"##;

pub const TS_PAGE: &str = r##"<html><head><title>Lumen — TypeScript</title></head><body>
<h1>TypeScript без компилятора</h1>
<p>Тег script type="text/typescript": браузер снимает типы (аннотации, interface, type, enum, generics, as) и исполняет код.</p>
<p id="tsout">Скрипт TypeScript ещё не выполнен.</p>
<h2>Диаграмма</h2>
<canvas id="tsc" width="360" height="160"></canvas>
<h2>Таблица значений</h2>
<table>
<tr><th>Точка</th><th>Расстояние</th></tr>
<tr><td>(3, 4)</td><td>5</td></tr>
<tr><td>(1, 1)</td><td>корень из 2</td></tr>
<tr><td>(6, 8)</td><td>10</td></tr>
</table>
<p><a href="lumen://js">JavaScript и canvas 2D</a> · <a href="lumen://webgl">WebGL</a></p>
<script type="text/typescript">
interface Point { x: number; y: number; }
type Mode = number;
enum State { Idle = 0, Run = 1 }
function dist(p: Point): number {
  return Math.sqrt(p.x * p.x + p.y * p.y);
}
function add(a: number, b: number): number { return a + b; }
let pts: Point[] = [{ x: 3, y: 4 }, { x: 1, y: 1 }, { x: 6, y: 8 }];
let sum: number = 0;
for (let i: number = 0; i < pts.length; i++) {
  sum += dist(pts[i]);
}
let state: State = State.Run;
let msg: string = "Сумма расстояний: " + sum.toFixed(2) + ", режим: " + (state === State.Run ? "Run" : "Idle") + ", add(2, 3) = " + add(2, 3);
document.getElementById("tsout").textContent = msg;
const cv: HTMLElement = document.getElementById("tsc") as HTMLElement;
const ctx = cv.getContext("2d");
ctx.fillStyle = "#0c1322";
ctx.fillRect(0, 0, 360, 160);
for (let i: number = 0; i < pts.length; i++) {
  const h: number = dist(pts[i]) * 12;
  ctx.fillStyle = "#6fe3b0";
  ctx.fillRect(40 + i * 100, 140 - h, 56, h);
}
ctx.fillStyle = "#6d9eff";
ctx.beginPath();
ctx.arc(320, 30, 14, 0, 6.283185);
ctx.fill();
</script>
</body></html>"##;
