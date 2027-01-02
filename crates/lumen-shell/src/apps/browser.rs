//! Браузер Lumen: реальная загрузка http/https через curl (в фоновом потоке),
//! собственный HTML-рендерер (заголовки, абзацы, списки, ссылки, разделители, код),
//! встроенные страницы «lumen://start/guide/compat», file://, история и прокрутка.

use std::collections::HashMap;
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
    /// Цвет текста из CSS (None — цвет темы или ссылки по умолчанию).
    pub color: Option<u32>,
    pub bold: bool,
    /// Размер шрифта в px (0 — обычный 15 px).
    pub size: i32,
}

#[derive(Clone, Debug)]
pub enum Block {
    Heading {
        text: String,
        level: u8,
        color: Option<u32>,
        align: i32,
        mt: i32,
        mb: i32,
    },
    Text {
        runs: Vec<Run>,
        kind: u8, // 0 — абзац, 1 — пункт списка, 2 — цитата
        align: i32,
    },
    Hr,
    Code(String),
    /// Таблица: строки и ячейки (первая строка — заголовок).
    Table(Vec<Vec<String>>),
    /// Canvas-холст, нарисованный скриптом (canvas 2D или WebGL).
    Canvas { id: String, w: i32, h: i32 },
    /// Изображение (PNG/JPEG/Data URI).
    Image {
        src: String,
        alt: String,
        w: Option<i32>,
        h: Option<i32>,
        radius: i32,
        align: i32,
    },
    /// Блок-карточка: фон, рамка, отступы и вложенные блоки.
    Card {
        bg: Option<u32>,
        border: Option<(u32, i32)>,
        radius: i32,
        pad: [i32; 4],
        mt: i32,
        mb: i32,
        max_w: Option<i32>,
        align: i32,
        blocks: Vec<Block>,
    },
    /// Кнопка-ссылка (ссылка с цветным фоном).
    Button {
        label: String,
        href: Option<String>,
        bg: u32,
        fg: u32,
        radius: i32,
        align: i32,
    },
}

/// Декодированное изображение страницы (цвета 0xRRGGBB, alpha — опционально).
#[derive(Clone)]
pub struct Img {
    pub w: i32,
    pub h: i32,
    pub px: Vec<u32>,
    pub alpha: Option<Vec<u8>>,
}

#[derive(Debug)]
struct FetchResult {
    status: u16,
    content_type: String,
    final_url: String,
    body: String,
    error: Option<String>,
    /// Скачанные картинки страницы: (абсолютный URL, байты).
    images: Vec<(String, Vec<u8>)>,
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
            images: Vec::new(),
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
                    images: Vec::new(),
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
                images: Vec::new(),
            }
        }
    }
}

/// Загрузка двоичных данных (картинок) через curl. Ограничения: 10 секунд, 2 МБ.
fn fetch_bytes(url: &str) -> Option<Vec<u8>> {
    let out = Command::new(CURL)
        .args([
            "-sS",
            "-L",
            "--max-time",
            "10",
            "--max-filesize",
            "2000000",
            "-A",
            "Mozilla/5.0 (X11; Linux x86_64) LumenBrowser/1.0",
            "--proto",
            "=http,https",
            url,
        ])
        .env("PATH", "/usr/local/bin:/usr/bin:/bin")
        .env("HOME", "/home/user")
        .output()
        .ok()?;
    if !out.status.success() || out.stdout.is_empty() || out.stdout.len() > 2_000_000 {
        return None;
    }
    Some(out.stdout)
}

/// Ищет <img src=...> в HTML и возвращает до 10 абсолютных http(s)-адресов.
fn collect_img_srcs(html: &str, base: &str) -> Vec<String> {
    let lower = html.to_ascii_lowercase();
    let mut out: Vec<String> = Vec::new();
    let mut pos = 0usize;
    while let Some(a) = lower[pos..].find("<img") {
        let start = pos + a;
        let Some(gt) = html[start..].find('>') else { break };
        let tag = &html[start + 4..start + gt];
        let attrs = parse_attrs(tag);
        let get = |k: &str| -> Option<String> {
            attrs
                .iter()
                .find(|(n, _)| n.eq_ignore_ascii_case(k))
                .map(|(_, v)| v.trim().to_string())
        };
        let src = get("src")
            .filter(|s| !s.is_empty() && !s.to_ascii_lowercase().starts_with("data:"))
            .or_else(|| get("data-src"))
            .or_else(|| get("data-original"));
        if let Some(src) = src {
            let resolved = resolve_url(base, &src);
            let low = resolved.to_ascii_lowercase();
            if (low.starts_with("http://") || low.starts_with("https://"))
                && !out.iter().any(|u| u == &resolved)
            {
                out.push(resolved);
            }
        }
        if out.len() >= 10 {
            break;
        }
        pos = start + gt.max(1);
    }
    out
}

#[derive(Clone, Debug)]
pub struct Page {
    pub url: String,
    pub title: String,
    pub blocks: Vec<Block>,
    /// Прямоугольники ссылок в координатах страницы: (x, y, w, h, url).
    pub links: Vec<(i32, i32, i32, i32, String)>,
    pub height: i32,
    /// Фон и цвет текста страницы из CSS (None — тёмная тема браузера).
    pub bg: Option<u32>,
    pub text: Option<u32>,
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

// ------------------------------------------------------------- HTML tree -----

#[derive(Clone, Debug)]
struct HNode {
    tag: String,
    attrs: Vec<(String, String)>,
    children: Vec<HItem>,
}

#[derive(Clone, Debug)]
enum HItem {
    Node(HNode),
    Text(String),
}

impl HNode {
    fn attr(&self, name: &str) -> Option<String> {
        self.attrs
            .iter()
            .find(|(k, _)| k.eq_ignore_ascii_case(name))
            .map(|(_, v)| v.clone())
    }
    fn classes(&self) -> Vec<String> {
        self.attr("class")
            .map(|c| c.split_whitespace().map(|s| s.to_string()).collect())
            .unwrap_or_default()
    }
}

/// Разбор атрибутов тега (строка после имени тега).
fn parse_attrs(tag: &str) -> Vec<(String, String)> {
    let b = tag.as_bytes();
    let n = tag.len();
    let mut i = 0usize;
    while i < n && !b[i].is_ascii_whitespace() {
        i += 1;
    }
    let mut out = Vec::new();
    while i < n {
        while i < n && (b[i].is_ascii_whitespace() || b[i] == b'/') {
            i += 1;
        }
        if i >= n {
            break;
        }
        let ns = i;
        while i < n && !b[i].is_ascii_whitespace() && b[i] != b'=' && b[i] != b'/' {
            i += 1;
        }
        let name = tag[ns..i].to_ascii_lowercase();
        while i < n && b[i].is_ascii_whitespace() {
            i += 1;
        }
        let mut val = String::new();
        if i < n && b[i] == b'=' {
            i += 1;
            while i < n && b[i].is_ascii_whitespace() {
                i += 1;
            }
            if i < n && (b[i] == b'"' || b[i] == b'\'') {
                let q = b[i];
                i += 1;
                let vs = i;
                while i < n && b[i] != q {
                    i += 1;
                }
                val = tag[vs..i.min(n)].to_string();
                if i < n {
                    i += 1;
                }
            } else {
                let vs = i;
                while i < n && !b[i].is_ascii_whitespace() {
                    i += 1;
                }
                val = tag[vs..i].to_string();
            }
        }
        if !name.is_empty() {
            out.push((name, decode_entities(&val)));
        }
        if i == ns {
            i += 1;
        }
    }
    out
}

/// Превращает HTML в дерево узлов (для обхода с наследованием CSS-стилей).
fn parse_tree(html: &str) -> HNode {
    let b = html.as_bytes();
    let n = b.len();
    let mut stack: Vec<HNode> = vec![HNode {
        tag: "#root".to_string(),
        attrs: Vec::new(),
        children: Vec::new(),
    }];
    let mut i = 0usize;
    while i < n {
        if b[i] == b'<' {
            if html[i..].starts_with("<!--") {
                if let Some(e) = html[i + 4..].find("-->") {
                    i = i + 4 + e + 3;
                } else {
                    break;
                }
                continue;
            }
            if i + 1 < n && (b[i + 1] == b'!' || b[i + 1] == b'?') {
                match html[i..].find('>') {
                    Some(e) => i += e + 1,
                    None => break,
                }
                continue;
            }
            if i + 1 < n && b[i + 1] == b'/' {
                let mut j = i + 2;
                let ns = j;
                while j < n && b[j] != b'>' {
                    j += 1;
                }
                let name = html[ns..j].trim().to_ascii_lowercase();
                i = (j + 1).min(n);
                if let Some(pos) = stack
                    .iter()
                    .rposition(|node| node.tag.eq_ignore_ascii_case(&name))
                {
                    if pos > 0 {
                        while stack.len() > pos {
                            let done = stack.pop().unwrap();
                            stack.last_mut().unwrap().children.push(HItem::Node(done));
                        }
                    }
                }
                continue;
            }
            let mut j = i + 1;
            if j >= n || !b[j].is_ascii_alphabetic() {
                stack
                    .last_mut()
                    .unwrap()
                    .children
                    .push(HItem::Text("<".to_string()));
                i += 1;
                continue;
            }
            let ns = j;
            while j < n && !b[j].is_ascii_whitespace() && b[j] != b'>' && b[j] != b'/' {
                j += 1;
            }
            let name = html[ns..j].to_ascii_lowercase();
            let tag_start = i + 1;
            let mut k = j;
            let mut quote = 0u8;
            while k < n {
                let c = b[k];
                if quote != 0 {
                    if c == quote {
                        quote = 0;
                    }
                } else if c == b'"' || c == b'\'' {
                    quote = c;
                } else if c == b'>' {
                    break;
                }
                k += 1;
            }
            let tag_end = k.min(n);
            let raw_tag = &html[tag_start..tag_end];
            let attrs = parse_attrs(raw_tag);
            let self_close = tag_end > 0 && b[tag_end - 1] == b'/';
            i = (tag_end + 1).min(n);
            let mut node = HNode {
                tag: name.clone(),
                attrs,
                children: Vec::new(),
            };
            let void = matches!(
                name.as_str(),
                "br" | "hr" | "img" | "input" | "meta" | "link" | "area" | "base" | "col"
                    | "embed" | "source" | "track" | "wbr"
            );
            if self_close || void {
                stack.last_mut().unwrap().children.push(HItem::Node(node));
                continue;
            }
            if matches!(name.as_str(), "script" | "style" | "title" | "textarea") {
                let close = format!("</{}", name);
                let rest = &html[i..];
                let lower = rest.to_ascii_lowercase();
                let end = lower.find(&close).unwrap_or(rest.len());
                let raw = &rest[..end];
                if !raw.is_empty() {
                    node.children.push(HItem::Text(decode_entities(raw)));
                }
                stack.last_mut().unwrap().children.push(HItem::Node(node));
                i += end;
                if i < n {
                    if let Some(gt) = html[i..].find('>') {
                        i += gt + 1;
                    } else {
                        i = n;
                    }
                }
                continue;
            }
            stack.push(node);
            continue;
        }
        let s = i;
        while i < n && b[i] != b'<' {
            i += 1;
        }
        let txt = decode_entities(&html[s..i]);
        if !txt.is_empty() {
            stack.last_mut().unwrap().children.push(HItem::Text(txt));
        }
    }
    while stack.len() > 1 {
        let done = stack.pop().unwrap();
        stack.last_mut().unwrap().children.push(HItem::Node(done));
    }
    stack.pop().unwrap()
}

fn collect_text(node: &HNode) -> String {
    fn rec(n: &HNode, out: &mut String) {
        for ch in &n.children {
            match ch {
                HItem::Text(t) => out.push_str(t),
                HItem::Node(c) => {
                    if matches!(c.tag.as_str(), "script" | "style") {
                        continue;
                    }
                    if c.tag == "br" {
                        out.push(' ');
                    } else {
                        rec(c, out);
                        out.push(' ');
                    }
                }
            }
        }
    }
    let mut out = String::new();
    rec(node, &mut out);
    out
}

fn collect_pre(node: &HNode) -> String {
    fn rec(n: &HNode, out: &mut String) {
        for ch in &n.children {
            match ch {
                HItem::Text(t) => out.push_str(t),
                HItem::Node(c) => {
                    if c.tag == "br" {
                        out.push('\n');
                    } else {
                        rec(c, out);
                    }
                }
            }
        }
    }
    let mut out = String::new();
    rec(node, &mut out);
    out
}

fn collect_table_rows(node: &HNode, rows: &mut Vec<Vec<String>>) {
    for ch in &node.children {
        if let HItem::Node(n) = ch {
            match n.tag.as_str() {
                "tr" => {
                    let mut row = Vec::new();
                    for c in &n.children {
                        if let HItem::Node(cn) = c {
                            if cn.tag == "td" || cn.tag == "th" {
                                let t = collect_text(cn)
                                    .split_whitespace()
                                    .collect::<Vec<_>>()
                                    .join(" ");
                                row.push(t);
                            }
                        }
                    }
                    if !row.is_empty() {
                        rows.push(row);
                    }
                }
                "thead" | "tbody" | "tfoot" => collect_table_rows(n, rows),
                _ => {}
            }
        }
    }
}

fn is_inline_tag(tag: &str) -> bool {
    matches!(
        tag,
        "span"
            | "b"
            | "strong"
            | "i"
            | "em"
            | "small"
            | "font"
            | "u"
            | "s"
            | "code"
            | "mark"
            | "label"
            | "time"
            | "sup"
            | "sub"
            | "abbr"
            | "cite"
            | "q"
            | "wbr"
            | "ins"
            | "del"
            | "br"
    )
}

fn only_inline(node: &HNode) -> bool {
    node.children.iter().all(|c| match c {
        HItem::Text(_) => true,
        HItem::Node(n) => is_inline_tag(&n.tag) && only_inline(n),
    })
}

fn extract_css(html: &str) -> String {
    let lower = html.to_ascii_lowercase();
    let mut css = String::new();
    let mut pos = 0usize;
    while let Some(a) = lower[pos..].find("<style") {
        let start = pos + a;
        let Some(gt) = html[start..].find('>') else { break };
        let body_start = start + gt + 1;
        let Some(rel_end) = lower[body_start..].find("</style") else {
            break;
        };
        let body_end = body_start + rel_end;
        css.push_str(&html[body_start..body_end]);
        css.push('\n');
        pos = body_end + 1;
    }
    css
}

// ------------------------------------------------------------- CSS -----------

#[derive(Clone, Debug)]
struct CssSel {
    tag: Option<String>,
    id: Option<String>,
    classes: Vec<String>,
    spec: i32,
}

impl CssSel {
    fn matches(&self, tag: &str, id: &str, classes: &[String]) -> bool {
        if let Some(t) = &self.tag {
            if !t.eq_ignore_ascii_case(tag) {
                return false;
            }
        }
        if let Some(i) = &self.id {
            if i != id {
                return false;
            }
        }
        for c in &self.classes {
            if !classes.iter().any(|x| x == c) {
                return false;
            }
        }
        true
    }
}

#[derive(Clone, Debug)]
struct CssRule {
    sels: Vec<CssSel>,
    style: Style,
    order: usize,
}

#[derive(Clone, Debug, Default)]
struct Style {
    color: Option<u32>,
    bg: Option<u32>,
    font_size: Option<i32>,
    bold: Option<bool>,
    align: Option<i32>,
    pad: Option<[i32; 4]>,
    margin: Option<[i32; 4]>,
    radius: Option<i32>,
    border: Option<(u32, i32)>,
    max_w: Option<i32>,
    width: Option<i32>,
    height: Option<i32>,
    display_none: bool,
}

fn strip_css_comments(s: &str) -> String {
    let b = s.as_bytes();
    let mut out = String::with_capacity(s.len());
    let mut i = 0usize;
    while i < b.len() {
        if i + 1 < b.len() && b[i] == b'/' && b[i + 1] == b'*' {
            if let Some(e) = s[i + 2..].find("*/") {
                i = i + 2 + e + 2;
            } else {
                break;
            }
        } else {
            let ch = s[i..].chars().next().unwrap();
            out.push(ch);
            i += ch.len_utf8();
        }
    }
    out
}

fn split_decls(decls: &str) -> Vec<(String, String)> {
    let mut out = Vec::new();
    let mut cur = String::new();
    let mut depth = 0i32;
    for ch in decls.chars() {
        match ch {
            '(' => {
                depth += 1;
                cur.push(ch);
            }
            ')' => {
                depth -= 1;
                cur.push(ch);
            }
            ';' if depth <= 0 => {
                push_decl(&cur, &mut out);
                cur.clear();
            }
            _ => cur.push(ch),
        }
    }
    push_decl(&cur, &mut out);
    out
}

fn push_decl(raw: &str, out: &mut Vec<(String, String)>) {
    if let Some((p, v)) = raw.split_once(':') {
        let p = p.trim().to_ascii_lowercase();
        let v = v.trim().to_string();
        if !p.is_empty() && !v.is_empty() {
            out.push((p, v));
        }
    }
}

fn parse_css(css: &str) -> Vec<CssRule> {
    let clean = strip_css_comments(css);
    let b = clean.as_bytes();
    let n = b.len();
    let mut out: Vec<CssRule> = Vec::new();
    let mut i = 0usize;
    let mut order = 0usize;
    while i < n {
        while i < n && b[i].is_ascii_whitespace() {
            i += 1;
        }
        if i >= n {
            break;
        }
        let sel_start = i;
        let mut j = i;
        while j < n && b[j] != b'{' && b[j] != b'}' && b[j] != b';' {
            j += 1;
        }
        if j >= n {
            break;
        }
        if b[j] == b'}' || b[j] == b';' {
            i = j + 1;
            continue;
        }
        let sel_text = clean[sel_start..j].trim().to_string();
        let body_start = j + 1;
        let mut depth = 1usize;
        let mut k = body_start;
        while k < n && depth > 0 {
            if b[k] == b'{' {
                depth += 1;
            } else if b[k] == b'}' {
                depth -= 1;
            }
            k += 1;
        }
        let body_end = if depth == 0 { k - 1 } else { n };
        let decls = &clean[body_start..body_end.min(n)];
        i = k;
        if sel_text.starts_with('@') {
            continue;
        }
        let mut style = Style::default();
        parse_decls(decls, &mut style);
        let mut sels = Vec::new();
        for part in sel_text.split(',') {
            if let Some(sel) = parse_selector(part) {
                sels.push(sel);
            }
        }
        if !sels.is_empty() {
            out.push(CssRule {
                sels,
                style,
                order,
            });
            order += 1;
        }
    }
    out
}

fn parse_selector(s: &str) -> Option<CssSel> {
    let s = s.trim();
    if s.is_empty()
        || s.contains(':')
        || s.contains('[')
        || s.contains('>')
        || s.contains('+')
        || s.contains('~')
    {
        return None;
    }
    let tok = s.split_whitespace().last()?;
    if tok == "*" {
        return Some(CssSel {
            tag: None,
            id: None,
            classes: Vec::new(),
            spec: 0,
        });
    }
    let mut tag = String::new();
    let mut id: Option<String> = None;
    let mut classes: Vec<String> = Vec::new();
    let mut cur = String::new();
    let mut mode = 0u8; // 0 — тег, 1 — класс, 2 — id
    for ch in tok.chars() {
        if ch == '.' || ch == '#' {
            if !cur.is_empty() {
                match mode {
                    1 => classes.push(std::mem::take(&mut cur)),
                    2 => id = Some(std::mem::take(&mut cur)),
                    _ => tag = std::mem::take(&mut cur),
                }
            }
            mode = if ch == '.' { 1 } else { 2 };
        } else if ch.is_ascii_alphanumeric() || ch == '-' || ch == '_' {
            cur.push(ch);
        } else {
            return None;
        }
    }
    if !cur.is_empty() {
        match mode {
            1 => classes.push(cur),
            2 => id = Some(cur),
            _ => tag = cur,
        }
    }
    let mut spec = 0;
    if id.is_some() {
        spec += 100;
    }
    spec += classes.len() as i32 * 10;
    if !tag.is_empty() {
        spec += 1;
    }
    Some(CssSel {
        tag: if tag.is_empty() {
            None
        } else {
            Some(tag.to_ascii_lowercase())
        },
        id,
        classes,
        spec,
    })
}

fn parse_px(v: &str) -> Option<i32> {
    let v = v.trim().to_ascii_lowercase();
    if v.is_empty() || v.ends_with('%') {
        return None;
    }
    let mut num = String::new();
    for ch in v.chars() {
        if ch.is_ascii_digit() || ch == '.' || ch == '-' {
            num.push(ch);
        } else {
            break;
        }
    }
    let x: f32 = num.parse().ok()?;
    if x < 0.0 {
        return Some(0);
    }
    let factor = if v.ends_with("pt") {
        1.333
    } else if v.ends_with("rem") || v.ends_with("em") {
        16.0
    } else {
        1.0
    };
    Some((x * factor).round() as i32)
}

fn parse_first_float(v: &str) -> Option<f32> {
    let mut num = String::new();
    for ch in v.trim().chars() {
        if ch.is_ascii_digit() || ch == '.' || ch == '-' {
            num.push(ch);
        } else if !num.is_empty() {
            break;
        }
    }
    num.parse().ok()
}

fn parse_first_px(v: &str) -> Option<i32> {
    let v = v.trim();
    let mut num = String::new();
    let mut suffix = String::new();
    for ch in v.chars() {
        if ch.is_ascii_digit() || ch == '.' || ch == '-' {
            if suffix.is_empty() {
                num.push(ch);
            }
        } else if !ch.is_whitespace() && num.is_empty() == false {
            if suffix.len() < 4 {
                suffix.push(ch);
            }
        }
    }
    let x: f32 = num.parse().ok()?;
    let factor = if suffix.starts_with("pt") {
        1.333
    } else if suffix.starts_with("rem") || suffix.starts_with("em") {
        16.0
    } else {
        1.0
    };
    Some((x.max(0.0) * factor).round() as i32)
}

fn parse_box(v: &str) -> Option<[i32; 4]> {
    let parts: Vec<i32> = v
        .split_whitespace()
        .filter(|t| !t.eq_ignore_ascii_case("auto"))
        .filter_map(parse_px)
        .collect();
    match parts.len() {
        1 => Some([parts[0], parts[0], parts[0], parts[0]]),
        2 => Some([parts[0], parts[1], parts[0], parts[1]]),
        3 => Some([parts[0], parts[1], parts[2], parts[1]]),
        4 => Some([parts[0], parts[1], parts[2], parts[3]]),
        _ => None,
    }
}

fn parse_color(s: &str) -> Option<u32> {
    let s = s.trim().trim_matches(|c| c == ';' || c == '"' || c == '\'').trim();
    let low = s.to_ascii_lowercase();
    if low.is_empty()
        || low == "none"
        || low == "transparent"
        || low == "inherit"
        || low == "currentcolor"
        || low == "initial"
    {
        return None;
    }
    if let Some(h) = low.strip_prefix('#') {
        let hex: String = h.chars().take_while(|c| c.is_ascii_hexdigit()).collect();
        if hex.len() == 3 {
            let r = u8::from_str_radix(&hex[0..1], 16).ok()?;
            let g = u8::from_str_radix(&hex[1..2], 16).ok()?;
            let b = u8::from_str_radix(&hex[2..3], 16).ok()?;
            return Some(
                ((r as u32 * 17) << 16) | ((g as u32 * 17) << 8) | (b as u32 * 17),
            );
        }
        if hex.len() >= 6 {
            let r = u8::from_str_radix(&hex[0..2], 16).ok()?;
            let g = u8::from_str_radix(&hex[2..4], 16).ok()?;
            let b = u8::from_str_radix(&hex[4..6], 16).ok()?;
            return Some(((r as u32) << 16) | ((g as u32) << 8) | b as u32);
        }
        return None;
    }
    if low.starts_with("rgb") {
        if let Some(a) = low.find('(') {
            if let Some(b) = low.find(')') {
                let inner = &low[a + 1..b];
                let parts: Vec<&str> = inner
                    .split(|c| c == ',' || c == ' ' || c == '/')
                    .map(|p| p.trim())
                    .filter(|p| !p.is_empty())
                    .collect();
                if parts.len() >= 3 {
                    let rr = parse_rgb_part(parts[0])?;
                    let gg = parse_rgb_part(parts[1])?;
                    let bb = parse_rgb_part(parts[2])?;
                    if parts.len() >= 4 {
                        let al: f32 = parts[3].trim_end_matches('%').parse().unwrap_or(1.0);
                        let al = if parts[3].ends_with('%') { al / 100.0 } else { al };
                        if al <= 0.01 {
                            return None;
                        }
                    }
                    return Some(((rr as u32) << 16) | ((gg as u32) << 8) | bb as u32);
                }
            }
        }
    }
    const NAMED: &[(&str, u32)] = &[
        ("black", 0x000000),
        ("white", 0xFFFFFF),
        ("red", 0xD32F2F),
        ("green", 0x2E7D32),
        ("blue", 0x1565C0),
        ("yellow", 0xF4C430),
        ("orange", 0xFB8C00),
        ("purple", 0x7B1FA2),
        ("gray", 0x808080),
        ("grey", 0x808080),
        ("silver", 0xC0C0C0),
        ("maroon", 0x800000),
        ("navy", 0x000080),
        ("teal", 0x008080),
        ("aqua", 0x00FFFF),
        ("cyan", 0x00BCD4),
        ("lime", 0x7CB342),
        ("olive", 0x808000),
        ("fuchsia", 0xFF00FF),
        ("magenta", 0xFF00FF),
        ("pink", 0xF48FB1),
        ("brown", 0x795548),
        ("gold", 0xFFD700),
        ("lightgray", 0xD3D3D3),
        ("lightgrey", 0xD3D3D3),
        ("darkgray", 0xA9A9A9),
        ("darkgrey", 0xA9A9A9),
        ("whitesmoke", 0xF5F5F5),
        ("beige", 0xF5F5DC),
        ("ivory", 0xFFFFF0),
        ("lavender", 0xE6E6FA),
        ("coral", 0xFF7F50),
        ("salmon", 0xFA8072),
        ("tomato", 0xFF6347),
        ("crimson", 0xDC143C),
        ("indigo", 0x4B0082),
        ("violet", 0xEE82EE),
        ("turquoise", 0x40E0D0),
        ("skyblue", 0x87CEEB),
        ("steelblue", 0x4682B4),
        ("royalblue", 0x4169E1),
        ("forestgreen", 0x228B22),
        ("seagreen", 0x2E8B57),
        ("darkblue", 0x00008B),
        ("darkgreen", 0x006400),
        ("darkred", 0x8B0000),
        ("midnightblue", 0x191970),
    ];
    NAMED
        .iter()
        .find(|(n, _)| *n == low)
        .map(|(_, c)| *c)
}

fn parse_rgb_part(p: &str) -> Option<u8> {
    let p = p.trim();
    if let Some(v) = p.strip_suffix('%') {
        let f: f32 = v.parse().ok()?;
        Some((f * 2.55).round().clamp(0.0, 255.0) as u8)
    } else {
        let f: f32 = p.parse().ok()?;
        Some(f.round().clamp(0.0, 255.0) as u8)
    }
}

fn strip_urls(v: &str) -> String {
    let low = v.to_ascii_lowercase();
    let mut out = String::new();
    let mut i = 0usize;
    while i < v.len() {
        if low[i..].starts_with("url(") {
            if let Some(end) = low[i..].find(')') {
                i += end + 1;
                continue;
            }
            break;
        }
        let ch = v[i..].chars().next().unwrap();
        out.push(ch);
        i += ch.len_utf8();
    }
    out
}

fn extract_color(v: &str) -> Option<u32> {
    let cleaned = strip_urls(v);
    if let Some(c) = parse_color(&cleaned) {
        return Some(c);
    }
    if let Some(pos) = cleaned.find('#') {
        let tok: String = cleaned[pos..]
            .chars()
            .take_while(|c| c.is_ascii_hexdigit() || *c == '#')
            .collect();
        if let Some(c) = parse_color(&tok) {
            return Some(c);
        }
    }
    let low = cleaned.to_ascii_lowercase();
    if let Some(pos) = low.find("rgb") {
        if let Some(end) = low[pos..].find(')') {
            if let Some(c) = parse_color(&cleaned[pos..pos + end + 1]) {
                return Some(c);
            }
        }
    }
    for word in cleaned.split(|c: char| c.is_whitespace() || c == ',' || c == '(' || c == ')') {
        if let Some(c) = parse_color(word) {
            return Some(c);
        }
    }
    None
}

fn parse_decls(decls: &str, st: &mut Style) {
    for (prop, val) in split_decls(decls) {
        let low = val.to_ascii_lowercase();
        match prop.as_str() {
            "color" => {
                if let Some(c) = parse_color(&val) {
                    st.color = Some(c);
                }
            }
            "background-color" => {
                if let Some(c) = parse_color(&val) {
                    st.bg = Some(c);
                }
            }
            "background" => {
                if let Some(c) = extract_color(&val) {
                    st.bg = Some(c);
                }
            }
            "font-size" => {
                if let Some(px) = parse_px(&val) {
                    st.font_size = Some(px.clamp(10, 44));
                }
            }
            "font-weight" => {
                st.bold = Some(
                    low == "bold"
                        || low == "bolder"
                        || low.parse::<i32>().map(|n| n >= 600).unwrap_or(false),
                );
            }
            "text-align" => {
                st.align = Some(match low.as_str() {
                    "center" => 1,
                    "right" | "end" => 2,
                    _ => 0,
                });
            }
            "padding" => {
                if let Some(b) = parse_box(&val) {
                    st.pad = Some(b);
                }
            }
            "padding-top" => {
                let mut p = st.pad.unwrap_or([0; 4]);
                p[0] = parse_px(&val).unwrap_or(0).clamp(0, 80);
                st.pad = Some(p);
            }
            "padding-right" => {
                let mut p = st.pad.unwrap_or([0; 4]);
                p[1] = parse_px(&val).unwrap_or(0).clamp(0, 80);
                st.pad = Some(p);
            }
            "padding-bottom" => {
                let mut p = st.pad.unwrap_or([0; 4]);
                p[2] = parse_px(&val).unwrap_or(0).clamp(0, 80);
                st.pad = Some(p);
            }
            "padding-left" => {
                let mut p = st.pad.unwrap_or([0; 4]);
                p[3] = parse_px(&val).unwrap_or(0).clamp(0, 80);
                st.pad = Some(p);
            }
            "margin" => {
                if let Some(b) = parse_box(&val) {
                    st.margin = Some(b);
                }
            }
            "margin-top" => {
                let mut m = st.margin.unwrap_or([0; 4]);
                m[0] = parse_px(&val).unwrap_or(0).clamp(0, 80);
                st.margin = Some(m);
            }
            "margin-bottom" => {
                let mut m = st.margin.unwrap_or([0; 4]);
                m[2] = parse_px(&val).unwrap_or(0).clamp(0, 80);
                st.margin = Some(m);
            }
            "border-radius" => {
                if let Some(px) = parse_first_px(&val) {
                    st.radius = Some(px.clamp(0, 48));
                }
            }
            "border" => {
                if low == "none" || low == "0" || low.starts_with("0 ") {
                    st.border = None;
                } else {
                    let bw = parse_first_float(&val)
                        .map(|f| f.round() as i32)
                        .filter(|v| *v >= 0)
                        .unwrap_or(1)
                        .clamp(0, 8);
                    if bw > 0 {
                        let color = extract_color(&val).unwrap_or(0x888888);
                        st.border = Some((color, bw));
                    }
                }
            }
            "border-color" => {
                if let Some(c) = extract_color(&val) {
                    let mut b = st.border.unwrap_or((c, 1));
                    b.0 = c;
                    st.border = Some(b);
                }
            }
            "border-width" => {
                if let Some(px) = parse_first_px(&val) {
                    let mut b = st.border.unwrap_or((0x888888, 1));
                    b.1 = px.clamp(0, 8);
                    if b.1 > 0 {
                        st.border = Some(b);
                    }
                }
            }
            "max-width" => {
                if let Some(px) = parse_px(&val) {
                    if px >= 80 {
                        st.max_w = Some(px);
                    }
                }
            }
            "width" => {
                if let Some(px) = parse_px(&val) {
                    if px >= 24 {
                        st.width = Some(px);
                    }
                }
            }
            "height" => {
                if let Some(px) = parse_px(&val) {
                    if px >= 16 {
                        st.height = Some(px);
                    }
                }
            }
            "display" => {
                st.display_none = low == "none";
            }
            "visibility" => {
                if low == "hidden" {
                    st.display_none = true;
                }
            }
            _ => {}
        }
    }
}

#[derive(Clone, Debug)]
struct ElemStyle {
    color: u32,
    bg: Option<u32>,
    size: i32,
    bold: bool,
    align: i32,
    pad: [i32; 4],
    margin: [i32; 4],
    radius: i32,
    border: Option<(u32, i32)>,
    max_w: Option<i32>,
    width: Option<i32>,
    height: Option<i32>,
    display_none: bool,
}

impl ElemStyle {
    fn root() -> ElemStyle {
        ElemStyle {
            color: 0,
            bg: None,
            size: 15,
            bold: false,
            align: 0,
            pad: [0; 4],
            margin: [0; 4],
            radius: 0,
            border: None,
            max_w: None,
            width: None,
            height: None,
            display_none: false,
        }
    }
    fn apply(&mut self, st: &Style) {
        if let Some(v) = st.color {
            self.color = v;
        }
        if let Some(v) = st.bg {
            self.bg = Some(v);
        }
        if let Some(v) = st.font_size {
            self.size = v;
        }
        if let Some(v) = st.bold {
            self.bold = v;
        }
        if let Some(v) = st.align {
            self.align = v;
        }
        if let Some(v) = st.pad {
            self.pad = v;
        }
        if let Some(v) = st.margin {
            self.margin = v;
        }
        if let Some(v) = st.radius {
            self.radius = v;
        }
        if let Some(v) = st.border {
            self.border = Some(v);
        }
        if let Some(v) = st.max_w {
            self.max_w = Some(v);
        }
        if let Some(v) = st.width {
            self.width = Some(v);
        }
        if let Some(v) = st.height {
            self.height = Some(v);
        }
        if st.display_none {
            self.display_none = true;
        }
    }
}

fn compute_style(node: &HNode, parent: &ElemStyle, rules: &[CssRule]) -> ElemStyle {
    let mut st = ElemStyle::root();
    st.color = parent.color;
    st.size = parent.size;
    st.bold = parent.bold;
    st.align = parent.align;
    match node.tag.as_str() {
        "b" | "strong" | "th" => st.bold = true,
        "h1" => {
            st.bold = true;
            st.size = 30;
        }
        "h2" => {
            st.bold = true;
            st.size = 22;
        }
        "h3" | "h4" | "h5" | "h6" => {
            st.bold = true;
            st.size = 17;
        }
        "small" => st.size = 13,
        _ => {}
    }
    let tag = node.tag.as_str();
    let id = node.attr("id").unwrap_or_default();
    let classes = node.classes();
    let mut matched: Vec<(i32, usize, &Style)> = Vec::new();
    for r in rules {
        let mut best = -1;
        for s in &r.sels {
            if s.matches(tag, &id, &classes) && s.spec > best {
                best = s.spec;
            }
        }
        if best >= 0 {
            matched.push((best, r.order, &r.style));
        }
    }
    matched.sort_by(|a, b| a.0.cmp(&b.0).then(a.1.cmp(&b.1)));
    for (_, _, sty) in matched {
        st.apply(sty);
    }
    if let Some(inl) = node.attr("style") {
        let mut sty = Style::default();
        parse_decls(&inl, &mut sty);
        st.apply(&sty);
    }
    st
}

// ------------------------------------------------------------- Builder -------

struct Builder {
    blocks: Vec<Block>,
    cur: Vec<Run>,
    cur_kind: u8,
    cur_align: i32,
    href: Option<String>,
    title: String,
    page_bg: Option<u32>,
    page_text: Option<u32>,
    rules: Vec<CssRule>,
    base_url: String,
}

impl Builder {
    fn new(base_url: &str) -> Builder {
        Builder {
            blocks: Vec::new(),
            cur: Vec::new(),
            cur_kind: 0,
            cur_align: 0,
            href: None,
            title: String::new(),
            page_bg: None,
            page_text: None,
            rules: Vec::new(),
            base_url: base_url.to_string(),
        }
    }

    fn flush(&mut self) {
        if self.cur.is_empty() {
            return;
        }
        let runs = std::mem::take(&mut self.cur);
        let kind = self.cur_kind;
        self.blocks.push(Block::Text {
            runs,
            kind,
            align: self.cur_align,
        });
    }

    fn push_text(&mut self, text: &str, st: &ElemStyle) {
        for raw in text.split_whitespace() {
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
            self.cur.push(Run {
                text: w,
                href: self.href.clone(),
                color: if st.color != 0 {
                    Some(st.color)
                } else {
                    None
                },
                bold: st.bold,
                size: st.size,
            });
        }
    }

    fn add_img(&mut self, node: &HNode, st: &ElemStyle) {
        let raw = node.attr("src").unwrap_or_default().trim().to_string();
        if raw.is_empty() {
            return;
        }
        let src = if raw.to_ascii_lowercase().starts_with("data:") {
            raw.clone()
        } else {
            resolve_url(&self.base_url, &raw)
        };
        if src.is_empty() {
            return;
        }
        // отбрасываем пиксели-трекеры 1×1
        let w_attr_raw = node.attr("width");
        let h_attr_raw = node.attr("height");
        let w_small = w_attr_raw
            .as_ref()
            .and_then(|v| parse_px(v))
            .map(|v| v <= 2)
            .unwrap_or(false);
        let h_small = h_attr_raw
            .as_ref()
            .and_then(|v| parse_px(v))
            .map(|v| v <= 2)
            .unwrap_or(false);
        if w_small && h_small {
            return;
        }
        if w_small && h_attr_raw.is_none() {
            // width="1" без height — почти всегда трекер
            return;
        }
        let aw = w_attr_raw.as_ref().and_then(|v| parse_px(v)).filter(|v| *v > 2);
        let ah = h_attr_raw.as_ref().and_then(|v| parse_px(v)).filter(|v| *v > 2);
        let w = st.width.or(aw);
        let h = st.height.or(ah);
        if let (Some(wv), Some(hv)) = (w, h) {
            if wv <= 2 && hv <= 2 {
                return;
            }
        }
        let alt = node.attr("alt").unwrap_or_default();
        self.blocks.push(Block::Image {
            src,
            alt,
            w,
            h,
            radius: st.radius,
            align: st.align,
        });
    }

    fn parse(&mut self, html: &str) {
        self.rules = parse_css(&extract_css(html));
        let root = parse_tree(html);
        let base = ElemStyle::root();
        for ch in &root.children {
            self.walk(ch, &base);
        }
        self.flush();
    }

    fn walk(&mut self, item: &HItem, parent: &ElemStyle) {
        match item {
            HItem::Text(t) => self.push_text(t, parent),
            HItem::Node(node) => {
                let tag = node.tag.as_str();
                if tag == "title" {
                    if self.title.is_empty() {
                        let t = collect_text(node);
                        let t = t.trim().to_string();
                        if !t.is_empty() {
                            self.title = t;
                        }
                    }
                    return;
                }
                if matches!(
                    tag,
                    "style"
                        | "script"
                        | "noscript"
                        | "template"
                        | "iframe"
                        | "svg"
                        | "object"
                        | "embed"
                        | "meta"
                        | "link"
                        | "head"
                ) {
                    return;
                }
                let mut st = compute_style(node, parent, &self.rules);
                if st.display_none {
                    return;
                }
                if tag == "html" || tag == "body" {
                    if let Some(bg) = st.bg {
                        if tag == "body" || self.page_bg.is_none() {
                            self.page_bg = Some(bg);
                        }
                    }
                    if st.color != 0 && (tag == "body" || self.page_text.is_none()) {
                        self.page_text = Some(st.color);
                    }
                    for ch in &node.children {
                        self.walk(ch, &st);
                    }
                    return;
                }
                match tag {
                    "br" => self.flush(),
                    "hr" => {
                        self.flush();
                        self.blocks.push(Block::Hr);
                    }
                    "img" => {
                        self.flush();
                        self.add_img(node, &st);
                    }
                    "canvas" => {
                        self.flush();
                        let id = node.attr("id").unwrap_or_default().trim().to_string();
                        let w = node
                            .attr("width")
                            .and_then(|s| s.trim().parse::<i32>().ok())
                            .unwrap_or(300)
                            .clamp(16, 1200);
                        let h = node
                            .attr("height")
                            .and_then(|s| s.trim().parse::<i32>().ok())
                            .unwrap_or(150)
                            .clamp(16, 900);
                        self.blocks.push(Block::Canvas { id, w, h });
                    }
                    "table" => {
                        self.flush();
                        let mut rows = Vec::new();
                        collect_table_rows(node, &mut rows);
                        if !rows.is_empty() {
                            self.blocks.push(Block::Table(rows));
                        }
                    }
                    "pre" => {
                        self.flush();
                        let t = collect_pre(node);
                        self.blocks
                            .push(Block::Code(t.trim_end_matches('\n').to_string()));
                    }
                    "h1" | "h2" | "h3" | "h4" | "h5" | "h6" => {
                        self.flush();
                        let text = collect_text(node)
                            .split_whitespace()
                            .collect::<Vec<_>>()
                            .join(" ");
                        if !text.is_empty() {
                            let level = match tag {
                                "h1" => 1,
                                "h2" => 2,
                                _ => 3,
                            };
                            let mt = st.margin[0].max(0);
                            let mb = if st.margin[2] > 0 { st.margin[2] } else { 6 };
                            self.blocks.push(Block::Heading {
                                text,
                                level,
                                color: if st.color != 0 {
                                    Some(st.color)
                                } else {
                                    None
                                },
                                align: st.align,
                                mt,
                                mb,
                            });
                        }
                    }
                    "a" => {
                        let raw = node.attr("href").unwrap_or_default();
                        let raw = raw.trim().to_string();
                        let low = raw.to_ascii_lowercase();
                        let href = if raw.is_empty()
                            || low.starts_with("javascript:")
                            || low.starts_with("mailto:")
                            || low.starts_with("tel:")
                        {
                            None
                        } else {
                            let r = resolve_url(&self.base_url, &raw);
                            if r.is_empty() {
                                None
                            } else {
                                Some(r)
                            }
                        };
                        let label = collect_text(node)
                            .split_whitespace()
                            .collect::<Vec<_>>()
                            .join(" ");
                        let is_button = st.bg.is_some() && !label.is_empty() && only_inline(node);
                        if is_button {
                            self.flush();
                            self.blocks.push(Block::Button {
                                label,
                                href,
                                bg: st.bg.unwrap_or(ACCENT),
                                fg: if st.color != 0 { st.color } else { 0xFFFFFF },
                                radius: st.radius.max(10),
                                align: st.align,
                            });
                            return;
                        }
                        let old = self.href.clone();
                        self.href = href;
                        for ch in &node.children {
                            self.walk(ch, &st);
                        }
                        self.href = old;
                    }
                    "li" | "blockquote" => {
                        self.flush();
                        let pk = self.cur_kind;
                        let pa = self.cur_align;
                        self.cur_kind = if tag == "li" { 1 } else { 2 };
                        self.cur_align = st.align;
                        for ch in &node.children {
                            self.walk(ch, &st);
                        }
                        self.flush();
                        self.cur_kind = pk;
                        self.cur_align = pa;
                    }
                    "p" | "div" | "section" | "article" | "header" | "footer" | "main"
                    | "aside" | "nav" | "figure" | "figcaption" | "form" | "fieldset"
                    | "center" | "dt" | "dd" | "address" | "details" | "summary" | "dialog"
                    | "tr" | "td" | "th" => {
                        if tag == "center" && parent.align == 0 {
                            st.align = 1;
                        }
                        self.flush();
                        let pa = self.cur_align;
                        self.cur_align = st.align;
                        let has_box = st.bg.is_some()
                            || st.border.is_some()
                            || st.pad != [0, 0, 0, 0]
                            || st.radius > 0
                            || st.max_w.is_some()
                            || st.width.is_some();
                        if has_box {
                            let saved_blocks = std::mem::take(&mut self.blocks);
                            let saved_cur = std::mem::take(&mut self.cur);
                            let saved_kind = self.cur_kind;
                            self.cur_kind = 0;
                            for ch in &node.children {
                                self.walk(ch, &st);
                            }
                            self.flush();
                            let inner = std::mem::replace(&mut self.blocks, saved_blocks);
                            self.cur = saved_cur;
                            self.cur_kind = saved_kind;
                            self.blocks.push(Block::Card {
                                bg: st.bg,
                                border: st.border,
                                radius: st.radius,
                                pad: st.pad,
                                mt: st.margin[0].max(0),
                                mb: if st.margin[2] > 0 { st.margin[2] } else { 0 },
                                max_w: st.max_w.or(st.width),
                                align: st.align,
                                blocks: inner,
                            });
                        } else {
                            for ch in &node.children {
                                self.walk(ch, &st);
                            }
                            self.flush();
                        }
                        self.cur_align = pa;
                    }
                    "ul" | "ol" => {
                        self.flush();
                        for ch in &node.children {
                            self.walk(ch, &st);
                        }
                        self.flush();
                    }
                    _ => {
                        for ch in &node.children {
                            self.walk(ch, &st);
                        }
                    }
                }
            }
        }
    }
}

// ------------------------------------------------------------- images -------

fn b64_decode(s: &str) -> Option<Vec<u8>> {
    fn val(c: u8) -> Option<u8> {
        match c {
            b'A'..=b'Z' => Some(c - b'A'),
            b'a'..=b'z' => Some(c - b'a' + 26),
            b'0'..=b'9' => Some(c - b'0' + 52),
            b'+' => Some(62),
            b'/' => Some(63),
            _ => None,
        }
    }
    let mut out = Vec::new();
    let mut buf = 0u32;
    let mut bits = 0u32;
    for &c in s.as_bytes() {
        if c == b'=' {
            break;
        }
        if let Some(v) = val(c) {
            buf = (buf << 6) | v as u32;
            bits += 6;
            if bits >= 8 {
                bits -= 8;
                out.push((buf >> bits) as u8);
            }
        }
    }
    Some(out)
}

fn scale_img(img: Img) -> Img {
    let scale = (960.0 / img.w.max(1) as f32)
        .min(720.0 / img.h.max(1) as f32)
        .min(1.0);
    if scale >= 1.0 {
        return img;
    }
    let nw = ((img.w as f32 * scale).round() as i32).max(1);
    let nh = ((img.h as f32 * scale).round() as i32).max(1);
    let mut px = vec![0u32; (nw * nh) as usize];
    let alpha = img
        .alpha
        .as_ref()
        .map(|_| vec![255u8; (nw * nh) as usize]);
    let mut alpha_out = alpha;
    for y in 0..nh {
        let sy = ((y as f32 / scale) as i32).clamp(0, img.h - 1);
        for x in 0..nw {
            let sx = ((x as f32 / scale) as i32).clamp(0, img.w - 1);
            let si = (sy * img.w + sx) as usize;
            px[(y * nw + x) as usize] = img.px.get(si).copied().unwrap_or(0);
            if let (Some(ao), Some(ai)) = (alpha_out.as_mut(), img.alpha.as_ref()) {
                ao[(y * nw + x) as usize] = ai.get(si).copied().unwrap_or(255);
            }
        }
    }
    Img {
        w: nw,
        h: nh,
        px,
        alpha: alpha_out,
    }
}

fn decode_image(bytes: &[u8]) -> Option<Img> {
    if bytes.len() < 8 {
        return None;
    }
    let mut w = 0i32;
    let mut h = 0i32;
    let mut px: Vec<u32> = Vec::new();
    let mut alpha: Option<Vec<u8>> = None;
    if bytes.starts_with(b"\x89PNG\r\n\x1a\n") {
        let mut dec = png::Decoder::new(std::io::Cursor::new(bytes));
        dec.set_transformations(png::Transformations::EXPAND | png::Transformations::STRIP_16);
        let mut reader = dec.read_info().ok()?;
        let mut buf = vec![0u8; reader.output_buffer_size()];
        let info = reader.next_frame(&mut buf).ok()?;
        w = info.width as i32;
        h = info.height as i32;
        let data = &buf[..info.buffer_size()];
        match info.color_type {
            png::ColorType::Rgb => {
                for c in data.chunks_exact(3) {
                    px.push(((c[0] as u32) << 16) | ((c[1] as u32) << 8) | c[2] as u32);
                }
            }
            png::ColorType::Rgba => {
                let mut al = Vec::with_capacity((w * h) as usize);
                for c in data.chunks_exact(4) {
                    px.push(((c[0] as u32) << 16) | ((c[1] as u32) << 8) | c[2] as u32);
                    al.push(c[3]);
                }
                alpha = Some(al);
            }
            png::ColorType::Grayscale => {
                for &g in data {
                    let v = g as u32;
                    px.push((v << 16) | (v << 8) | v);
                }
            }
            png::ColorType::GrayscaleAlpha => {
                let mut al = Vec::new();
                for c in data.chunks_exact(2) {
                    let v = c[0] as u32;
                    px.push((v << 16) | (v << 8) | v);
                    al.push(c[1]);
                }
                alpha = Some(al);
            }
            png::ColorType::Indexed => return None,
        }
    } else if bytes.starts_with(&[0xFF, 0xD8]) {
        let mut dec = jpeg_decoder::Decoder::new(std::io::Cursor::new(bytes));
        let pixels = dec.decode().ok()?;
        let info = dec.info()?;
        w = info.width as i32;
        h = info.height as i32;
        match info.pixel_format {
            jpeg_decoder::PixelFormat::RGB24 => {
                for c in pixels.chunks_exact(3) {
                    px.push(((c[0] as u32) << 16) | ((c[1] as u32) << 8) | c[2] as u32);
                }
            }
            jpeg_decoder::PixelFormat::L8 => {
                for &g in &pixels {
                    let v = g as u32;
                    px.push((v << 16) | (v << 8) | v);
                }
            }
            jpeg_decoder::PixelFormat::L16 => {
                for c in pixels.chunks_exact(2) {
                    let v = c[0] as u32;
                    px.push((v << 16) | (v << 8) | v);
                }
            }
            _ => return None,
        }
    } else {
        return None;
    }
    if w <= 0 || h <= 0 || px.len() < (w * h) as usize {
        return None;
    }
    Some(scale_img(Img { w, h, px, alpha }))
}

fn decode_data_uri(src: &str) -> Option<Img> {
    let rest = src.strip_prefix("data:")?;
    let comma = rest.find(',')?;
    let meta = rest[..comma].to_ascii_lowercase();
    let body = &rest[comma + 1..];
    if !meta.contains("base64") {
        return None;
    }
    let bytes = b64_decode(body.trim())?;
    if bytes.len() > 900_000 {
        return None;
    }
    decode_image(&bytes)
}

// ------------------------------------------------------------- layout --------

fn fermant_nothing() {}

fn heading_font<'a>(level: u8, fonts: &'a Fonts) -> &'a Font {
    match level {
        1 => &fonts.f30b,
        2 => &fonts.f22b,
        _ => &fonts.f17b,
    }
}

fn font_for<'a>(fonts: &'a Fonts, size: i32, bold: bool) -> &'a Font {
    if size >= 27 {
        if bold {
            &fonts.f30b
        } else {
            &fonts.f30
        }
    } else if size >= 21 {
        if bold {
            &fonts.f22b
        } else {
            &fonts.f22
        }
    } else if size >= 16 {
        if bold {
            &fonts.f17b
        } else {
            &fonts.f17
        }
    } else if size >= 14 {
        if bold {
            &fonts.f15b
        } else {
            &fonts.f15
        }
    } else if bold {
        &fonts.f13b
    } else {
        &fonts.f13
    }
}

struct WordPos {
    ri: usize,
    wi: usize,
    x: i32,
    w: i32,
}

fn layout_runs(runs: &[Run], avail: i32, fonts: &Fonts) -> (Vec<Vec<WordPos>>, i32) {
    let avail = avail.max(40);
    let mut lines: Vec<Vec<WordPos>> = vec![Vec::new()];
    let mut cw = 0i32;
    let mut line_h = 0i32;
    for (ri, run) in runs.iter().enumerate() {
        let sz = if run.size > 0 { run.size } else { 15 };
        let font = font_for(fonts, sz, run.bold);
        if font.line_height > line_h {
            line_h = font.line_height;
        }
        let sp = font.text_width(" ");
        for (wi, word) in run.text.split_whitespace().enumerate() {
            let ww = font.text_width(word);
            if cw > 0 && cw + sp + ww > avail {
                lines.push(Vec::new());
                cw = 0;
            }
            let x = if cw == 0 { 0 } else { cw + sp };
            lines.last_mut().unwrap().push(WordPos {
                ri,
                wi,
                x,
                w: ww,
            });
            cw = x + ww;
        }
    }
    if lines.len() == 1 && lines[0].is_empty() {
        lines.clear();
    }
    if line_h == 0 {
        line_h = fonts.f15.line_height;
    }
    (lines, line_h)
}

fn line_w(line: &[WordPos]) -> i32 {
    line.last().map(|w| w.x + w.w).unwrap_or(0)
}

fn text_indent(kind: u8) -> i32 {
    match kind {
        1 => 22,
        2 => 16,
        _ => 0,
    }
}

fn text_gap(kind: u8) -> i32 {
    match kind {
        0 => 10,
        1 => 6,
        _ => 8,
    }
}

fn code_lines(t: &str, fonts: &Fonts, clipw: i32) -> Vec<String> {
    let mut out: Vec<String> = Vec::new();
    let mut line = String::new();
    let mut cw = 0i32;
    for ch in t.chars() {
        if ch == '\n' {
            out.push(std::mem::take(&mut line));
            cw = 0;
            continue;
        }
        let adv = fonts.f13.char_advance(ch);
        if cw + adv > clipw && !line.is_empty() {
            out.push(std::mem::take(&mut line));
            cw = 0;
        }
        line.push(ch);
        cw += adv;
    }
    if !line.is_empty() || out.is_empty() {
        out.push(line);
    }
    out
}

fn image_geom(
    src: &str,
    w: Option<i32>,
    h: Option<i32>,
    avail: i32,
    images: &HashMap<String, Img>,
) -> (i32, i32) {
    let (iw, ih) = images
        .get(src)
        .map(|im| (im.w, im.h))
        .unwrap_or((0, 0));
    let avail = avail.max(16);
    let dw;
    let mut dh;
    match (w, h) {
        (Some(wv), Some(hv)) => {
            dw = wv.clamp(16, avail);
            dh = hv.clamp(16, 600);
        }
        (Some(wv), None) => {
            dw = wv.clamp(16, avail);
            dh = if iw > 0 && ih > 0 {
                (dw as f32 * ih as f32 / iw as f32).round() as i32
            } else {
                (dw as f32 * 0.6).round() as i32
            }
            .clamp(16, 600);
        }
        (None, Some(hv)) => {
            dh = hv.clamp(16, 600);
            dw = if iw > 0 && ih > 0 {
                (dh as f32 * iw as f32 / ih as f32).round() as i32
            } else {
                (dh as f32 * 1.6).round() as i32
            }
            .clamp(16, avail);
        }
        (None, None) => {
            if iw > 0 && ih > 0 {
                dw = iw.min(avail).max(16);
                dh = (dw as f32 * ih as f32 / iw as f32).round() as i32;
                if dh > 600 {
                    dh = 600;
                    let dw2 = (dh as f32 * iw as f32 / ih as f32).round() as i32;
                    return (dw2.clamp(16, avail), dh);
                }
                dh = dh.max(16);
            } else {
                dw = avail;
                dh = (avail as f32 * 0.5).round().clamp(80.0, 260.0) as i32;
            }
        }
    }
    (dw.max(16), dh.max(16))
}

fn layout_blocks(
    blocks: &[Block],
    x0: i32,
    mut y: i32,
    width: i32,
    fonts: &Fonts,
    images: &HashMap<String, Img>,
    links: &mut Vec<(i32, i32, i32, i32, String)>,
) -> i32 {
    for blk in blocks {
        match blk {
            Block::Heading {
                level, mt, mb, ..
            } => {
                let f = heading_font(*level, fonts);
                y += (*mt).max(0) + f.line_height + (*mb).max(0);
            }
            Block::Hr => y += 16,
            Block::Code(t) => {
                let lines = code_lines(t, fonts, (width - 20).max(40));
                y += lines.len() as i32 * 20 + 28;
            }
            Block::Table(rows) => {
                y += rows.len() as i32 * 26 + 14;
            }
            Block::Canvas { h, .. } => {
                y += (*h).clamp(16, 700) + 14;
            }
            Block::Image { src, w, h, .. } => {
                let (_, dh) = image_geom(src, *w, *h, width, images);
                y += dh + 14;
            }
            Block::Button {
                label,
                href,
                align,
                ..
            } => {
                let tw = fonts.f15b.text_width(label);
                let bw = (tw + 28).max(32);
                let bh = fonts.f15b.line_height + 14;
                let bx = x0
                    + match *align {
                        1 => ((width - bw) / 2).max(0),
                        2 => (width - bw).max(0),
                        _ => 0,
                    };
                if let Some(h) = href {
                    links.push((bx, y, bw, bh, h.clone()));
                }
                y += bh + 8;
            }
            Block::Text { runs, kind, align } => {
                let indent = text_indent(*kind);
                let (lines, line_h) = layout_runs(runs, (width - indent).max(40), fonts);
                for (li, line) in lines.iter().enumerate() {
                    let ly = y + li as i32 * line_h;
                    let off = match *align {
                        1 => ((width - indent - line_w(line)) / 2).max(0),
                        2 => (width - indent - line_w(line)).max(0),
                        _ => 0,
                    };
                    for wp in line {
                        if let Some(href) = &runs[wp.ri].href {
                            links.push((
                                x0 + indent + off + wp.x,
                                ly,
                                wp.w,
                                line_h,
                                href.clone(),
                            ));
                        }
                    }
                }
                y += lines.len().max(1) as i32 * line_h + text_gap(*kind);
            }
            Block::Card {
                pad,
                mt,
                mb,
                max_w,
                align,
                blocks: inner,
                ..
            } => {
                let cw = max_w.map(|v| v.min(width)).unwrap_or(width).max(120);
                let cx = x0
                    + match *align {
                        1 => ((width - cw) / 2).max(0),
                        _ => 0,
                    };
                let inner_w = (cw - pad[1] - pad[3]).max(60);
                let start = y + (*mt).max(0) + pad[0];
                let end = layout_blocks(inner, cx + pad[3], start, inner_w, fonts, images, links);
                let h = pad[0] + (end - start).max(0) + pad[2];
                y += (*mt).max(0) + h + (*mb).max(0);
            }
        }
    }
    y
}

fn measure_blocks(
    blocks: &[Block],
    width: i32,
    fonts: &Fonts,
    images: &HashMap<String, Img>,
) -> i32 {
    let mut links = Vec::new();
    layout_blocks(blocks, 0, 0, width, fonts, images, &mut links)
}

pub fn layout(
    html: &str,
    url: &str,
    fonts: &Fonts,
    width: i32,
    images: &HashMap<String, Img>,
) -> Page {
    let mut b = Builder::new(url);
    b.parse(html);
    let text_w = (width - PAGE_PAD_X * 2).max(80);
    let mut links: Vec<(i32, i32, i32, i32, String)> = Vec::new();
    let end = layout_blocks(
        &b.blocks,
        PAGE_PAD_X,
        PAGE_PAD_Y,
        text_w,
        fonts,
        images,
        &mut links,
    );
    Page {
        url: url.to_string(),
        title: if b.title.is_empty() {
            "Lumen Браузер".to_string()
        } else {
            b.title.clone()
        },
        blocks: b.blocks,
        links,
        height: end + PAGE_PAD_Y,
        bg: b.page_bg,
        text: b.page_text,
    }
}

// ------------------------------------------------------------- drawing -------

fn luminance(color: u32) -> u32 {
    let r = (color >> 16) & 0xFF;
    let g = (color >> 8) & 0xFF;
    let b = color & 0xFF;
    (r * 299 + g * 587 + b * 114) / 1000
}

fn border_rect(c: &mut Canvas, r: Rect, color: u32, view: Rect) {
    c.fill_rect_clip(r.x, r.y, r.w, 1, color, view);
    c.fill_rect_clip(r.x, r.bottom() - 1, r.w, 1, color, view);
    c.fill_rect_clip(r.x, r.y, 1, r.h, color, view);
    c.fill_rect_clip(r.right() - 1, r.y, 1, r.h, color, view);
}

struct DrawEnv<'a> {
    fonts: &'a Fonts,
    view: Rect,
    scroll: i32,
    web: Option<&'a crate::apps::webjs::WebRt>,
    images: &'a HashMap<String, Img>,
    hover_link: Option<(i32, i32, i32, i32)>,
    light: bool,
    page_bg: u32,
    page_text: u32,
    page_dim: u32,
    border: u32,
}

fn draw_blocks(
    c: &mut Canvas,
    blocks: &[Block],
    x0: i32,
    mut y: i32,
    width: i32,
    env: &DrawEnv,
) -> i32 {
    let view = env.view;
    for blk in blocks {
        match blk {
            Block::Heading {
                text,
                level,
                color,
                align,
                mt,
                mb,
            } => {
                let f = heading_font(*level, env.fonts);
                y += (*mt).max(0);
                let sy = y;
                if sy + f.line_height > view.y && sy < view.bottom() {
                    let tw = f.text_width(text);
                    let tx = x0
                        + match *align {
                            1 => ((width - tw) / 2).max(0),
                            2 => (width - tw).max(0),
                            _ => 0,
                        };
                    let col = color.unwrap_or(env.page_text);
                    f.draw_clip(c, tx, sy, text, col, Some(view));
                }
                y += f.line_height + (*mb).max(0);
            }
            Block::Hr => {
                if y + 8 > view.y && y < view.bottom() {
                    c.fill_rect_clip(x0, y + 6, width, 1, env.border, view);
                }
                y += 16;
            }
            Block::Code(t) => {
                let clipw = (width - 20).max(40);
                let lines_draw = code_lines(t, env.fonts, clipw);
                let bh = lines_draw.len() as i32 * 20 + 20;
                if y + bh > view.y && y < view.bottom() {
                    let r = Rect::new(x0, y, width, bh);
                    let bg = if env.light { 0xF1F5F9 } else { 0x0A1020 };
                    c.round_rect_a_clip(r, 10.0, bg, 1.0, view);
                    border_rect(c, r, env.border, view);
                    let clip = Rect::new(r.x + 10, r.y + 8, r.w - 20, r.h - 16);
                    let col = if env.light { 0x0F766E } else { MINT };
                    for (i, l) in lines_draw.iter().enumerate() {
                        env.fonts.f13.draw_clip(
                            c,
                            clip.x,
                            clip.y + i as i32 * 20,
                            l,
                            col,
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
                    let avail = width.max(120);
                    let mut cols = vec![56i32; ncols];
                    for row in rows {
                        for (ci, cell) in row.iter().enumerate() {
                            let w = env.fonts.f13.text_width(cell) + 18;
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
                    let (hdr_bg, row_bg, hdr_fg, cell_fg) = if env.light {
                        (0xE8EDF5u32, 0xF3F6FAu32, 0x1B1F24u32, 0x374151u32)
                    } else {
                        (0x18243C, 0x121B2E, TEXT, TEXT_DIM)
                    };
                    for (ri, row) in rows.iter().enumerate() {
                        let ry = y + ri as i32 * row_h;
                        if ry + row_h <= view.y || ry >= view.bottom() {
                            continue;
                        }
                        if ri % 2 == 0 || ri == 0 {
                            let bg = if ri == 0 { hdr_bg } else { row_bg };
                            c.fill_rect_clip(x0, ry, totw, row_h, bg, view);
                        }
                        let mut rx = x0;
                        for (ci, cell) in row.iter().enumerate() {
                            if ci >= ncols {
                                break;
                            }
                            let cw = cols[ci];
                            let cell_clip = Rect::new(rx + 6, ry, (cw - 10).max(8), row_h);
                            let clip2 = Rect::new(
                                cell_clip.x.max(view.x),
                                cell_clip.y,
                                cell_clip.w,
                                cell_clip.h,
                            );
                            let shown = ui::fit_text(&env.fonts.f13, cell, cell_clip.w);
                            let colr = if ri == 0 { hdr_fg } else { cell_fg };
                            env.fonts.f13.draw_clip(
                                c,
                                cell_clip.x,
                                ry + (row_h - env.fonts.f13.line_height) / 2,
                                &shown,
                                colr,
                                Some(clip2),
                            );
                            rx += cw;
                        }
                    }
                    for ri in 0..=nrows {
                        let ly = y + ri * row_h;
                        c.fill_rect_clip(x0, ly, totw, 1, env.border, view);
                    }
                }
                y += bh + 14;
            }
            Block::Canvas { id, w, h } => {
                let dw = (*w).min(width).max(16);
                let dh = (*h).clamp(16, 700);
                let r = Rect::new(x0, y, dw, dh);
                if r.bottom() > view.y && r.y < view.bottom() {
                    c.fill_rect_clip(
                        r.x,
                        r.y,
                        r.w,
                        r.h,
                        if env.light { 0x0A101C } else { 0x0A101C },
                        view,
                    );
                    let mut drawn = false;
                    if let Some(rt) = env.web {
                        if let Some((cw, ch, px)) = rt.canvas_pixels(id) {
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
                        env.fonts.f13.draw_clip(
                            c,
                            r.x + 10,
                            r.y + 10,
                            &format!("canvas «{}» — ещё не нарисован скриптом", id),
                            env.page_dim,
                            Some(view),
                        );
                    }
                    border_rect(c, r, env.border, view);
                }
                y += dh + 14;
            }
            Block::Image {
                src,
                alt,
                w,
                h,
                radius,
                align,
            } => {
                let (dw, dh) = image_geom(src, *w, *h, width, env.images);
                let ix = x0
                    + match *align {
                        1 => ((width - dw) / 2).max(0),
                        2 => (width - dw).max(0),
                        _ => 0,
                    };
                let r = Rect::new(ix, y, dw, dh);
                if r.bottom() > view.y && r.y < view.bottom() {
                    let ys = r.y.max(view.y).max(0);
                    let ye = r.bottom().min(view.bottom()).min(c.h);
                    let xs = r.x.max(view.x).max(0);
                    let xe = r.right().min(view.right()).min(c.w);
                    if let Some(im) = env.images.get(src) {
                        if xs < xe && ys < ye && im.w > 0 && im.h > 0 {
                            let cw_px = c.w as usize;
                            let cpx = &mut c.px;
                            let count = cpx.len();
                            for sy in ys..ye {
                                let sry = (((sy - r.y) as f32 / dh as f32) * im.h as f32) as i32;
                                if sry < 0 || sry >= im.h {
                                    continue;
                                }
                                for sx in xs..xe {
                                    let srx = (((sx - r.x) as f32 / dw as f32) * im.w as f32)
                                        as i32;
                                    if srx < 0 || srx >= im.w {
                                        continue;
                                    }
                                    let si = (sry * im.w + srx) as usize;
                                    let mut col = im.px.get(si).copied().unwrap_or(0) & 0xFFFFFF;
                                    if let Some(al) = &im.alpha {
                                        let a = al.get(si).copied().unwrap_or(255) as f32 / 255.0;
                                        if a < 0.99 {
                                            let bg = env.page_bg;
                                            let mix = |sh: u32| -> u32 {
                                                let s = ((col >> sh) & 0xFF) as f32;
                                                let b = ((bg >> sh) & 0xFF) as f32;
                                                (s * a + b * (1.0 - a))
                                                    .round()
                                                    .clamp(0.0, 255.0)
                                                    as u32
                                            };
                                            col = (mix(16) << 16) | (mix(8) << 8) | mix(0);
                                        }
                                    }
                                    let di = (sy as usize) * cw_px + sx as usize;
                                    if di < count {
                                        cpx[di] = col;
                                    }
                                }
                            }
                        }
                    } else {
                        let ph_bg = if env.light { 0xE5E7EB } else { 0x121B2E };
                        c.round_rect_a_clip(r, (*radius).max(8) as f32, ph_bg, 1.0, view);
                        border_rect(c, r, env.border, view);
                        let label = if alt.is_empty() {
                            "Изображение"
                        } else {
                            alt.as_str()
                        };
                        let shown = ui::fit_text(&env.fonts.f13, label, (dw - 20).max(20));
                        env.fonts.f13.draw_clip(
                            c,
                            r.x + 10,
                            r.y + 10,
                            &shown,
                            env.page_dim,
                            Some(view),
                        );
                    }
                }
                y += dh + 14;
            }
            Block::Button {
                label,
                bg,
                fg,
                radius,
                align,
                ..
            } => {
                let tw = env.fonts.f15b.text_width(label);
                let bw = (tw + 28).max(32);
                let bh = env.fonts.f15b.line_height + 14;
                let bx = x0
                    + match *align {
                        1 => ((width - bw) / 2).max(0),
                        2 => (width - bw).max(0),
                        _ => 0,
                    };
                if y + bh > view.y && y < view.bottom() {
                    let r = Rect::new(bx, y, bw, bh);
                    c.round_rect_a_clip(r, *radius as f32, *bg, 1.0, view);
                    env.fonts.f15b.draw_clip(
                        c,
                        bx + (bw - tw) / 2,
                        y + (bh - env.fonts.f15b.line_height) / 2,
                        label,
                        *fg,
                        Some(view),
                    );
                }
                y += bh + 8;
            }
            Block::Text { runs, kind, align } => {
                let indent = text_indent(*kind);
                let (lines, line_h) = layout_runs(runs, (width - indent).max(40), env.fonts);
                let total_h = lines.len().max(1) as i32 * line_h;
                if *kind == 1 {
                    let my = y + line_h / 2;
                    if my > view.y - 4 && my < view.bottom() + 4 {
                        c.circle(x0 as f32 + 8.0, my as f32, 3.0, ACCENT);
                    }
                }
                if *kind == 2 && y + total_h > view.y && y < view.bottom() {
                    let y0 = y.max(view.y);
                    let hh = (y + total_h - y0).min(view.bottom() - y0);
                    c.fill_rect_clip(x0, y0, 3, hh, ACCENT_DIM, view);
                }
                for (li, line) in lines.iter().enumerate() {
                    let sy = y + li as i32 * line_h;
                    if sy + line_h <= view.y || sy >= view.bottom() {
                        continue;
                    }
                    let off = match *align {
                        1 => ((width - indent - line_w(line)) / 2).max(0),
                        2 => (width - indent - line_w(line)).max(0),
                        _ => 0,
                    };
                    for wp in line {
                        let run = &runs[wp.ri];
                        let word = run.text.split_whitespace().nth(wp.wi).unwrap_or("");
                        let sx = x0 + indent + off + wp.x;
                        let sz = if run.size > 0 { run.size } else { 15 };
                        let font = font_for(env.fonts, sz, run.bold);
                        let is_hover = match env.hover_link {
                            Some((hx, hy, hw, hh)) => {
                                let px = sx - view.x;
                                let py = sy - view.y + env.scroll;
                                px >= hx - 2
                                    && px <= hx + hw + 2
                                    && py >= hy - 2
                                    && py <= hy + hh + 2
                            }
                            None => false,
                        };
                        if run.href.is_some() {
                            let def = if env.light { 0x2563EB } else { ACCENT };
                            let col = if is_hover {
                                if env.light {
                                    0x1D4ED8
                                } else {
                                    0xA9C8FF
                                }
                            } else {
                                run.color.unwrap_or(def)
                            };
                            font.draw_clip(c, sx, sy, word, col, Some(view));
                            c.fill_rect_clip(sx, sy + line_h - 2, wp.w, 1, col, view);
                        } else {
                            let col = run.color.unwrap_or(if *kind == 2 {
                                env.page_dim
                            } else {
                                env.page_text
                            });
                            font.draw_clip(c, sx, sy, word, col, Some(view));
                        }
                    }
                }
                y += total_h + text_gap(*kind);
            }
            Block::Card {
                bg,
                border,
                radius,
                pad,
                mt,
                mb,
                max_w,
                align,
                blocks: inner,
            } => {
                let cw = max_w.map(|v| v.min(width)).unwrap_or(width).max(120);
                let cx = x0
                    + match *align {
                        1 => ((width - cw) / 2).max(0),
                        _ => 0,
                    };
                let inner_w = (cw - pad[1] - pad[3]).max(60);
                let inner_h = measure_blocks(inner, inner_w, env.fonts, env.images);
                let h = pad[0] + inner_h + pad[2];
                let start = y + (*mt).max(0);
                if start + h > view.y && start < view.bottom() {
                    let r = Rect::new(cx, start, cw, h);
                    if let Some(bgc) = bg {
                        c.round_rect_a_clip(r, *radius as f32, *bgc, 1.0, view);
                    }
                    if let Some((bc, bw)) = border {
                        let bwc = (*bw).clamp(1, 4);
                        c.fill_rect_clip(r.x, r.y, r.w, bwc, *bc, view);
                        c.fill_rect_clip(r.x, r.bottom() - bwc, r.w, bwc, *bc, view);
                        c.fill_rect_clip(r.x, r.y, bwc, r.h, *bc, view);
                        c.fill_rect_clip(r.right() - bwc, r.y, bwc, r.h, *bc, view);
                    }
                    draw_blocks(c, inner, cx + pad[3], start + pad[0], inner_w, env);
                }
                y = start + h + (*mb).max(0);
            }
        }
    }
    y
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
        "zen" | "zen/" => Some(ZEN_PAGE),
        _ => None,
    }
}

/// Встроенная демонстрация «как лента Дзена»: CSS-карточки, кнопки и JPEG-картинки.
pub const ZEN_PAGE: &str = include_str!("../../../../assets/pages/zen.html");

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
    /// Декодированные изображения страницы (ключ — абсолютный URL или data:).
    images: HashMap<String, Img>,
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
            images: HashMap::new(),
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
        self.refresh_images();
    }

    /// Догружает картинки страницы: Data URI и локальные файлы (file://).
    /// Для http(s) картинки приходят в FetchResult из фонового потока.
    fn refresh_images(&mut self) {
        let html = self.raw_html.clone();
        let lower = html.to_ascii_lowercase();
        let mut pos = 0usize;
        while let Some(a) = lower[pos..].find("<img") {
            let start = pos + a;
            let Some(gt) = html[start..].find('>') else { break };
            let tag = &html[start + 4..start + gt];
            pos = start + gt.max(1);
            let attrs = parse_attrs(tag);
            let Some(src) = attrs
                .iter()
                .find(|(k, _)| k.eq_ignore_ascii_case("src"))
                .map(|(_, v)| v.trim().to_string())
            else {
                continue;
            };
            if src.is_empty() || self.images.contains_key(&src) {
                continue;
            }
            if src.to_ascii_lowercase().starts_with("data:") {
                if let Some(img) = decode_data_uri(&src) {
                    self.images.insert(src, img);
                }
                continue;
            }
            let resolved = resolve_url(&self.url, &src);
            if self.images.contains_key(&resolved) {
                continue;
            }
            if let Some(path) = resolved.strip_prefix("file://") {
                if let Ok(meta) = std::fs::metadata(path) {
                    if meta.len() <= 2_500_000 {
                        if let Ok(bytes) = std::fs::read(path) {
                            if let Some(img) = decode_image(&bytes) {
                                self.images.insert(resolved, img);
                            }
                        }
                    }
                }
            }
        }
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
        self.images.clear();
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
            let mut res =
                match std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| fetch_url(&u)))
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
                            images: Vec::new(),
                        }
                    }
                };
            // Если страница HTML — скачиваем до 10 картинок для отрисовки.
            if res.error.is_none() {
                let ct = res.content_type.to_lowercase();
                let looks_html = res.body.trim_start().starts_with('<');
                let is_plain = ct.starts_with("text/plain")
                    || ct.starts_with("application/json")
                    || ct.contains("xml");
                let is_html = ct.starts_with("text/html")
                    || ct.starts_with("application/xhtml")
                    || ct.is_empty()
                    || looks_html;
                if is_html && !is_plain {
                    let srcs = collect_img_srcs(&res.body, &res.final_url);
                    for src in srcs {
                        if let Some(bytes) = fetch_bytes(&src) {
                            res.images.push((src, bytes));
                        }
                    }
                }
            }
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
            self.refresh_images();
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

    fn apply_fetch(&mut self, mut res: FetchResult) {
        let fetched_images = std::mem::take(&mut res.images);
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
            self.images.clear();
            for (url, bytes) in &fetched_images {
                if let Some(img) = decode_image(bytes) {
                    self.images.insert(url.clone(), img);
                }
            }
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
            self.page = Some(layout(
                &self.raw_html,
                &self.url,
                fonts,
                view.w,
                &self.images,
            ));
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
        let page = match self.page.take() {
            Some(p) => p,
            None => return,
        };
        let web = self.web.take();
        let images = std::mem::take(&mut self.images);
        let page_bg = page.bg.unwrap_or(0x0F1626);
        let light = luminance(page_bg) > 140;
        let (def_text, def_dim) = if light {
            (0x1B1F24u32, 0x5A6472u32)
        } else {
            (TEXT, TEXT_DIM)
        };
        let page_text = page.text.unwrap_or(def_text);
        let page_dim = if light { 0x5A6472 } else { def_dim };
        let border = if light { 0xD5DBE4 } else { BORDER_SOFT };
        c.fill_rect_clip(view.x, view.y, view.w, view.h, page_bg, view);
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
        let env = DrawEnv {
            fonts,
            view,
            scroll: self.scroll,
            web: web.as_ref(),
            images: &images,
            hover_link,
            light,
            page_bg,
            page_text,
            page_dim,
            border,
        };
        let y = view.y + PAGE_PAD_Y - self.scroll;
        let _ = draw_blocks(c, &page.blocks, view.x + PAGE_PAD_X, y, text_w, &env);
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
        self.images = images;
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
<li>Локальные страницы: lumen://start, lumen://guide, lumen://compat, lumen://js, lumen://webgl, lumen://ts, lumen://zen и file:///путь/файл.html</li>
<li>HTML и CSS: цвета, фоны, карточки, рамки, отступы, выравнивание, кнопки, <b>картинки PNG/JPEG</b>, таблицы, <b>canvas</b>.</li>
<li>JavaScript: собственный интерпретатор (переменные, функции, стрелочные функции, циклы, массивы, объекты, DOM, таймеры, Math, JSON, canvas 2D, WebGL).</li>
<li>TypeScript: script type="text/typescript" — типы снимаются на лету (interface, type, enum, generics, as).</li>
</ul>
<h2>Демонстрации</h2>
<p><b><a href="lumen://zen">Лента «Дзен»</a></b> — CSS-карточки, кнопки и картинки.</p>
<p><b><a href="lumen://js">JavaScript и canvas 2D</a></b> — кнопки, DOM, анимация на холсте.</p>
<p><b><a href="lumen://webgl">WebGL</a></b> — вращающийся треугольник: шейдеры, uniform mat4, растеризация.</p>
<p><b><a href="lumen://ts">TypeScript</a></b> — аннотации типов, interface, enum и canvas.</p>
<h2>Попробуйте</h2>
<p>Откройте <b><a href="https://example.com">https://example.com</a></b> или <b><a href="http://neverssl.com">http://neverssl.com</a></b>, затем нажмите <b><a href="lumen://guide">Руководство</a></b> и вернитесь кнопкой «Назад».</p>
<blockquote>Браузер — часть Lumen OS. Страницы рисуются собственным HTML/CSS-рендерером: поддерживаются цвета, фоны, карточки, изображения PNG/JPEG, ограниченный набор CSS-свойств; JavaScript и TypeScript исполняются встроенным движком.</blockquote>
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
