//! Веб-рантайм браузера Lumen: DOM, HTML-парсер и сериализация для рендерера,
//! canvas 2D, программный WebGL, собственный интерпретатор JavaScript (ES5/ES6-подмножество)
//! и транспилятор TypeScript (снятие типов). Всё без внешних зависимостей.

use std::cell::RefCell;
use std::collections::HashMap;
use std::rc::Rc;
use std::time::Instant;

use crate::apps::webgl::{self, WebGl};

// ================================================================ DOM ========

#[derive(Clone)]
pub struct Node {
    pub tag: String,
    pub attrs: Vec<(String, String)>,
    pub children: Vec<usize>,
    pub text: String,
    pub parent: Option<usize>,
}

impl Node {
    pub fn attr(&self, k: &str) -> Option<&str> {
        self.attrs.iter().find(|(a, _)| a == k).map(|(_, v)| v.as_str())
    }
}

pub struct Dom {
    pub nodes: Vec<Node>,
    pub body: usize,
    pub title: String,
    pub dirty: bool,
}

pub fn decode_entities(s: &str) -> String {
    if !s.contains('&') {
        return s.to_string();
    }
    let chars: Vec<char> = s.chars().collect();
    let mut out = String::with_capacity(s.len());
    let mut i = 0usize;
    let n = chars.len();
    while i < n {
        let c = chars[i];
        if c != '&' {
            out.push(c);
            i += 1;
            continue;
        }
        // ищем ';' не дальше 12 символов
        let mut j = i + 1;
        let limit = (i + 12).min(n);
        while j < limit && chars[j] != ';' && chars[j] != '&' && chars[j] != '<' {
            j += 1;
        }
        if j < n && chars[j] == ';' {
            let ent: String = chars[i + 1..j].iter().collect();
            let rep: Option<String> = if let Some(hex) = ent.strip_prefix("#x").or_else(|| ent.strip_prefix("#X")) {
                u32::from_str_radix(hex, 16).ok().and_then(char::from_u32).map(|c| c.to_string())
            } else if let Some(dec) = ent.strip_prefix('#') {
                dec.parse::<u32>().ok().and_then(char::from_u32).map(|c| c.to_string())
            } else {
                match ent.as_str() {
                    "amp" => Some("&".to_string()),
                    "lt" => Some("<".to_string()),
                    "gt" => Some(">".to_string()),
                    "quot" => Some("\"".to_string()),
                    "apos" => Some("'".to_string()),
                    "nbsp" => Some(" ".to_string()),
                    "copy" => Some("©".to_string()),
                    "mdash" => Some("—".to_string()),
                    "ndash" => Some("–".to_string()),
                    "laquo" => Some("«".to_string()),
                    "raquo" => Some("»".to_string()),
                    "hellip" => Some("…".to_string()),
                    "times" => Some("×".to_string()),
                    "middot" => Some("·".to_string()),
                    "deg" => Some("°".to_string()),
                    "euro" => Some("€".to_string()),
                    "rarr" => Some("→".to_string()),
                    "larr" => Some("←".to_string()),
                    _ => None,
                }
            };
            if let Some(r) = rep {
                out.push_str(&r);
                i = j + 1;
                continue;
            }
        }
        out.push(c);
        i += 1;
    }
    out
}

pub fn escape_html(s: &str) -> String {
    let mut out = String::with_capacity(s.len() + 8);
    for c in s.chars() {
        match c {
            '&' => out.push_str("&amp;"),
            '<' => out.push_str("&lt;"),
            '>' => out.push_str("&gt;"),
            '"' => out.push_str("&quot;"),
            _ => out.push(c),
        }
    }
    out
}

impl Dom {
    pub fn new() -> Dom {
        let body = Node { tag: "body".to_string(), attrs: Vec::new(), children: Vec::new(), text: String::new(), parent: Some(0) };
        // body сразу привязан к корню документа, чтобы сериализация видела его содержимое
        let root = Node { tag: "#document".to_string(), attrs: Vec::new(), children: vec![1], text: String::new(), parent: None };
        Dom { nodes: vec![root, body], body: 1, title: String::new(), dirty: false }
    }

    pub fn add_node(&mut self, tag: &str, attrs: Vec<(String, String)>, parent: usize) -> usize {
        let idx = self.nodes.len();
        self.nodes.push(Node { tag: tag.to_string(), attrs, children: Vec::new(), text: String::new(), parent: Some(parent) });
        self.nodes[parent].children.push(idx);
        idx
    }

    pub fn add_text(&mut self, text: &str, parent: usize) -> usize {
        let idx = self.nodes.len();
        self.nodes.push(Node { tag: "#text".to_string(), attrs: Vec::new(), children: Vec::new(), text: text.to_string(), parent: Some(parent) });
        self.nodes[parent].children.push(idx);
        idx
    }

    pub fn set_attr(&mut self, idx: usize, k: &str, v: &str) {
        if let Some(n) = self.nodes.get_mut(idx) {
            if let Some(pair) = n.attrs.iter_mut().find(|(a, _)| a == k) {
                pair.1 = v.to_string();
            } else {
                n.attrs.push((k.to_string(), v.to_string()));
            }
        }
    }

    pub fn remove_attr(&mut self, idx: usize, k: &str) {
        if let Some(n) = self.nodes.get_mut(idx) {
            n.attrs.retain(|(a, _)| a != k);
        }
    }

    pub fn detach(&mut self, idx: usize) {
        if let Some(p) = self.nodes.get(idx).and_then(|n| n.parent) {
            if let Some(node) = self.nodes.get_mut(p) {
                node.children.retain(|c| *c != idx);
            }
        }
        if let Some(n) = self.nodes.get_mut(idx) {
            n.parent = None;
        }
    }

    pub fn clear_children(&mut self, idx: usize) {
        let kids: Vec<usize> = self.nodes.get(idx).map(|n| n.children.clone()).unwrap_or_default();
        for c in kids {
            if let Some(n) = self.nodes.get_mut(c) {
                n.parent = None;
            }
        }
        if let Some(n) = self.nodes.get_mut(idx) {
            n.children.clear();
        }
    }

    fn collect_text(&self, idx: usize, out: &mut String) {
        let Some(n) = self.nodes.get(idx) else { return };
        if n.tag == "#text" {
            out.push_str(&n.text);
            return;
        }
        if n.tag == "script" || n.tag == "style" {
            return;
        }
        for c in &n.children {
            self.collect_text(*c, out);
        }
    }

    pub fn text_content(&self, idx: usize) -> String {
        let mut out = String::new();
        if let Some(n) = self.nodes.get(idx) {
            if n.tag == "script" || n.tag == "style" || n.tag == "title" || n.tag == "textarea" {
                // у этих элементов текст — собственное содержимое, а не текст потомков-элементов
                for c in &n.children {
                    if let Some(t) = self.nodes.get(*c) {
                        if t.tag == "#text" {
                            out.push_str(&t.text);
                        }
                    }
                }
                return out;
            }
        }
        self.collect_text(idx, &mut out);
        out
    }

    pub fn find_by_id(&self, id: &str) -> Option<usize> {
        self.nodes.iter().position(|n| n.tag != "#text" && n.attr("id") == Some(id))
    }

    pub fn serialize(&self) -> String {
        let mut out = String::new();
        if !self.title.is_empty() {
            out.push_str("<title>");
            out.push_str(&escape_html(&self.title));
            out.push_str("</title>");
        }
        for c in &self.nodes[0].children {
            self.ser_node(*c, &mut out);
        }
        out
    }

    fn ser_children(&self, idx: usize, out: &mut String) {
        if let Some(n) = self.nodes.get(idx) {
            for c in &n.children {
                self.ser_node(*c, out);
            }
        }
    }

    pub fn ser_subtree(&self, idx: usize, out: &mut String) {
        self.ser_node(idx, out);
    }

    fn ser_attrs(&self, n: &Node, out: &mut String, skip: &[&str]) {
        for (k, v) in &n.attrs {
            if skip.iter().any(|s| s.eq_ignore_ascii_case(k)) {
                continue;
            }
            // обработчики событий не нужны рендереру и не должны попадать в HTML
            if k.len() > 2 && k[..2].eq_ignore_ascii_case("on") {
                continue;
            }
            out.push(' ');
            out.push_str(k);
            out.push_str("=\"");
            out.push_str(&escape_html(v));
            out.push('"');
        }
    }

    fn ser_node(&self, idx: usize, out: &mut String) {
        let Some(n) = self.nodes.get(idx) else { return };
        match n.tag.as_str() {
            "#text" => out.push_str(&escape_html(&n.text)),
            "script" | "noscript" | "meta" | "link" | "template" | "iframe" | "svg" | "object" | "embed" | "title" => {}
            "style" => {
                // CSS-стили сохраняем: браузер разбирает их при вёрстке.
                out.push_str("<style>");
                for c in &n.children {
                    if let Some(t) = self.nodes.get(*c) {
                        if t.tag == "#text" {
                            out.push_str(&t.text);
                        }
                    }
                }
                out.push_str("</style>");
            }
            "html" | "head" => self.ser_children(idx, out),
            "canvas" => {
                let id = n.attr("id").unwrap_or("");
                let w = n.attr("width").and_then(|s| s.trim().parse::<i32>().ok()).unwrap_or(300);
                let h = n.attr("height").and_then(|s| s.trim().parse::<i32>().ok()).unwrap_or(150);
                out.push_str(&format!(
                    "<canvas id=\"{}\" width=\"{}\" height=\"{}\"",
                    escape_html(id),
                    w,
                    h
                ));
                self.ser_attrs(n, out, &["id", "width", "height"]);
                out.push_str("></canvas>");
            }
            "button" => {
                let text = self.text_content(idx).split_whitespace().collect::<Vec<_>>().join(" ");
                out.push_str(&format!("<a href=\"js:{}\"", idx));
                self.ser_attrs(n, out, &[]);
                out.push_str(&format!(">[ {} ]</a>", escape_html(&text)));
            }
            "input" => {
                let typ = n.attr("type").unwrap_or("text").to_lowercase();
                if typ == "hidden" {
                    return;
                }
                if typ == "checkbox" || typ == "radio" {
                    let on = n.attr("checked").is_some();
                    out.push_str(&format!("<a href=\"js:{}\">[{}]</a>", idx, if on { "x" } else { " " }));
                } else if typ == "button" || typ == "submit" || typ == "reset" {
                    let label = n.attr("value").unwrap_or("Кнопка");
                    out.push_str(&format!("<a href=\"js:{}\">[ {} ]</a>", idx, escape_html(label)));
                } else {
                    let val = n.attr("value").unwrap_or("");
                    let ph = n.attr("placeholder").unwrap_or("");
                    let shown = if val.is_empty() { ph } else { val };
                    out.push_str(&format!("[ {} ]", escape_html(shown)));
                }
            }
            "select" | "textarea" => {
                let t = self.text_content(idx).split_whitespace().collect::<Vec<_>>().join(" ");
                let val = n.attr("value").unwrap_or("");
                let shown = if t.is_empty() { val } else { &t };
                out.push_str(&format!("[ {} ]", escape_html(shown)));
            }
            "a" => {
                let raw = n.attr("href").unwrap_or("");
                let eff = if raw.trim().is_empty() || raw.trim_start().to_lowercase().starts_with("javascript:") {
                    format!("js:{}", idx)
                } else {
                    raw.to_string()
                };
                out.push_str(&format!("<a href=\"{}\"", escape_html(&eff)));
                self.ser_attrs(n, out, &["href"]);
                out.push('>');
                self.ser_children(idx, out);
                out.push_str("</a>");
            }
            "br" => out.push_str("<br>"),
            "hr" => out.push_str("<hr>"),
            "img" => {
                out.push_str("<img");
                self.ser_attrs(n, out, &[]);
                out.push('>');
            }
            tag => {
                out.push('<');
                out.push_str(tag);
                self.ser_attrs(n, out, &[]);
                out.push('>');
                self.ser_children(idx, out);
                out.push_str("</");
                out.push_str(tag);
                out.push('>');
            }
        }
    }
}

pub fn parse_html(html: &str, dom: &mut Dom, parent: usize) {
    let b: Vec<char> = html.chars().collect();
    let len = b.len();
    let mut i = 0usize;
    // для innerHTML: если родитель — body/документ, всё идёт туда
    let mut stack: Vec<usize> = vec![parent];
    while i < len {
        if b[i] == '<' {
            if i + 3 < len && b[i + 1] == '!' && b[i + 2] == '-' && b[i + 3] == '-' {
                i += 4;
                while i + 2 < len && !(b[i] == '-' && b[i + 1] == '-' && b[i + 2] == '>') {
                    i += 1;
                }
                i = (i + 3).min(len);
                continue;
            }
            if i + 1 < len && (b[i + 1] == '!' || b[i + 1] == '?') {
                while i < len && b[i] != '>' {
                    i += 1;
                }
                i = (i + 1).min(len);
                continue;
            }
            if i + 1 < len && b[i + 1] == '/' {
                let mut j = i + 2;
                let mut name = String::new();
                while j < len && (b[j].is_ascii_alphanumeric() || b[j] == '-' || b[j] == ':') {
                    name.push(b[j].to_ascii_lowercase());
                    j += 1;
                }
                while j < len && b[j] != '>' {
                    j += 1;
                }
                i = (j + 1).min(len);
                if let Some(pos) = stack.iter().rposition(|ix| dom.nodes[*ix].tag == name) {
                    if pos > 0 {
                        stack.truncate(pos);
                    }
                }
                continue;
            }
            let mut j = i + 1;
            if j >= len || !b[j].is_ascii_alphabetic() {
                let p = *stack.last().unwrap();
                let t = dom.add_text("<", p);
                let _ = t;
                i += 1;
                continue;
            }
            let mut name = String::new();
            while j < len && (b[j].is_ascii_alphanumeric() || b[j] == '-' || b[j] == ':') {
                name.push(b[j].to_ascii_lowercase());
                j += 1;
            }
            let mut attrs: Vec<(String, String)> = Vec::new();
            let mut self_close = false;
            loop {
                while j < len && b[j].is_whitespace() {
                    j += 1;
                }
                if j >= len {
                    break;
                }
                if b[j] == '>' {
                    j += 1;
                    break;
                }
                if b[j] == '/' {
                    if j + 1 < len && b[j + 1] == '>' {
                        self_close = true;
                        j += 2;
                        break;
                    }
                    j += 1;
                    continue;
                }
                let mut an = String::new();
                while j < len && !b[j].is_whitespace() && b[j] != '=' && b[j] != '>' && b[j] != '/' {
                    an.push(b[j].to_ascii_lowercase());
                    j += 1;
                }
                while j < len && b[j].is_whitespace() {
                    j += 1;
                }
                let mut av = String::new();
                if j < len && b[j] == '=' {
                    j += 1;
                    while j < len && b[j].is_whitespace() {
                        j += 1;
                    }
                    if j < len && (b[j] == '"' || b[j] == '\'') {
                        let q = b[j];
                        j += 1;
                        while j < len && b[j] != q {
                            av.push(b[j]);
                            j += 1;
                        }
                        if j < len {
                            j += 1;
                        }
                    } else {
                        while j < len && !b[j].is_whitespace() && b[j] != '>' {
                            av.push(b[j]);
                            j += 1;
                        }
                    }
                }
                if !an.is_empty() {
                    attrs.push((an, decode_entities(&av)));
                }
            }
            i = j;
            // авто-закрытие простых конструкций
            if matches!(name.as_str(), "li" | "p" | "td" | "th" | "tr" | "option") {
                while stack.len() > 1 {
                    let top = dom.nodes[*stack.last().unwrap()].tag.as_str();
                    let close = match name.as_str() {
                        "li" => top == "li",
                        "p" => top == "p",
                        "td" | "th" => top == "td" || top == "th",
                        "tr" => top == "tr" || top == "td" || top == "th",
                        "option" => top == "option",
                        _ => false,
                    };
                    if close {
                        stack.pop();
                    } else {
                        break;
                    }
                }
            }
            if name == "html" || name == "head" || name == "body" {
                if name == "body" {
                    stack.push(dom.body);
                } else {
                    let top = *stack.last().unwrap();
                    let idx = dom.add_node(&name, attrs, top);
                    stack.push(idx);
                }
                continue;
            }
            if name == "canvas" && !attrs.iter().any(|(k, _)| k == "id") {
                let id = format!("cv{}", dom.nodes.len());
                attrs.push(("id".to_string(), id));
            }
            let top = *stack.last().unwrap();
            let idx = dom.add_node(&name, attrs, top);
            let void = matches!(name.as_str(), "br" | "hr" | "img" | "input" | "meta" | "link" | "area" | "base" | "col" | "embed" | "source" | "track" | "wbr");
            if self_close || void {
                continue;
            }
            if matches!(name.as_str(), "script" | "style" | "title" | "textarea") {
                let mut raw = String::new();
                let pat: Vec<char> = format!("</{}", name).chars().collect();
                while i < len {
                    let mut found = false;
                    if b[i] == '<' && i + pat.len() <= len {
                        found = true;
                        for (k, pc) in pat.iter().enumerate() {
                            if b[i + k].to_ascii_lowercase() != *pc {
                                found = false;
                                break;
                            }
                        }
                    }
                    if found {
                        break;
                    }
                    raw.push(b[i]);
                    i += 1;
                }
                while i < len && b[i] != '>' {
                    i += 1;
                }
                i = (i + 1).min(len);
                if !raw.is_empty() {
                    let txt = decode_entities(&raw);
                    dom.add_text(&txt, idx);
                    if name == "title" && dom.title.is_empty() {
                        dom.title = txt.trim().to_string();
                    }
                }
                continue;
            }
            stack.push(idx);
            continue;
        }
        let s = i;
        while i < len && b[i] != '<' {
            i += 1;
        }
        let raw: String = b[s..i].iter().collect();
        let txt = decode_entities(&raw);
        if !txt.is_empty() {
            let p = *stack.last().unwrap();
            dom.add_text(&txt, p);
        }
    }
}

// ================================================================ canvas ====

pub fn named_color(t: &str) -> Option<u32> {
    Some(match t {
        "black" => 0x000000,
        "white" => 0xFFFFFF,
        "red" => 0xFF0000,
        "green" => 0x008000,
        "lime" => 0x00FF00,
        "blue" => 0x0000FF,
        "yellow" => 0xFFFF00,
        "cyan" | "aqua" => 0x00FFFF,
        "magenta" | "fuchsia" => 0xFF00FF,
        "silver" => 0xC0C0C0,
        "gray" | "grey" => 0x808080,
        "maroon" => 0x800000,
        "olive" => 0x808000,
        "purple" => 0x800080,
        "teal" => 0x008080,
        "navy" => 0x000080,
        "orange" => 0xFFA500,
        "gold" => 0xFFD700,
        "pink" => 0xFFC0CB,
        "brown" => 0xA52A2A,
        "darkblue" => 0x00008B,
        "darkgreen" => 0x006400,
        "darkgray" | "darkgrey" => 0xA9A9A9,
        "lightgray" | "lightgrey" => 0xD3D3D3,
        "skyblue" => 0x87CEEB,
        "coral" => 0xFF7F50,
        "tomato" => 0xFF6347,
        "violet" => 0xEE82EE,
        "indigo" => 0x4B0082,
        "turquoise" => 0x40E0D0,
        "beige" => 0xF5F5DC,
        "khaki" => 0xF0E68C,
        "salmon" => 0xFA8072,
        "steelblue" => 0x4682B4,
        "royalblue" => 0x4169E1,
        "crimson" => 0xDC143C,
        "darkred" => 0x8B0000,
        _ => return None,
    })
}

/// Разбор CSS-цвета: #rgb, #rgba, #rrggbb, #rrggbbaa, rgb(), rgba(), имена.
pub fn parse_color(s: &str) -> Option<(u32, f32)> {
    let t = s.trim().to_lowercase();
    if let Some(h) = t.strip_prefix('#') {
        let hx: Vec<char> = h.chars().collect();
        let d = |c: char| c.to_digit(16);
        return match hx.len() {
            3 | 4 => {
                let r = d(hx[0])? * 17;
                let g = d(hx[1])? * 17;
                let b = d(hx[2])? * 17;
                let a = if hx.len() == 4 { d(hx[3])? as f32 / 15.0 } else { 1.0 };
                Some(((r << 16) | (g << 8) | b, a))
            }
            6 | 8 => {
                let r = d(hx[0])? * 16 + d(hx[1])?;
                let g = d(hx[2])? * 16 + d(hx[3])?;
                let b = d(hx[4])? * 16 + d(hx[5])?;
                let a = if hx.len() == 8 { (d(hx[6])? * 16 + d(hx[7])?) as f32 / 255.0 } else { 1.0 };
                Some(((r << 16) | (g << 8) | b, a))
            }
            _ => None,
        };
    }
    if t.starts_with("rgb(") || t.starts_with("rgba(") {
        let inner = t.trim_start_matches("rgba(").trim_start_matches("rgb(").trim_end_matches(')');
        let parts: Vec<&str> = inner.split(',').collect();
        if parts.len() >= 3 {
            let r = parts[0].trim().parse::<f32>().ok()?.clamp(0.0, 255.0) as u32;
            let g = parts[1].trim().parse::<f32>().ok()?.clamp(0.0, 255.0) as u32;
            let b = parts[2].trim().parse::<f32>().ok()?.clamp(0.0, 255.0) as u32;
            let a = parts.get(3).and_then(|s| s.trim().parse::<f32>().ok()).unwrap_or(1.0).clamp(0.0, 1.0);
            return Some(((r << 16) | (g << 8) | b, a));
        }
        return None;
    }
    named_color(&t).map(|c| (c, 1.0))
}

pub fn blend_px(buf: &mut [u32], w: i32, h: i32, x: i32, y: i32, color: u32, a: f32) {
    if x < 0 || y < 0 || x >= w || y >= h || a <= 0.0 {
        return;
    }
    let idx = (y * w + x) as usize;
    if idx >= buf.len() {
        return;
    }
    if a >= 0.999 {
        buf[idx] = color & 0xFFFFFF;
        return;
    }
    let dst = buf[idx];
    let sr = ((color >> 16) & 0xFF) as f32;
    let sg = ((color >> 8) & 0xFF) as f32;
    let sb = (color & 0xFF) as f32;
    let dr = ((dst >> 16) & 0xFF) as f32;
    let dg = ((dst >> 8) & 0xFF) as f32;
    let db = (dst & 0xFF) as f32;
    let r = (sr * a + dr * (1.0 - a)).round() as u32;
    let g = (sg * a + dg * (1.0 - a)).round() as u32;
    let b = (sb * a + db * (1.0 - a)).round() as u32;
    buf[idx] = ((r & 0xFF) << 16) | ((g & 0xFF) << 8) | (b & 0xFF);
}

pub struct CanvasState {
    pub node: usize,
    pub w: i32,
    pub h: i32,
    pub px: Vec<u32>,
    pub gl: Option<WebGl>,
}

impl CanvasState {
    pub fn new(node: usize, w: i32, h: i32) -> CanvasState {
        let w = w.clamp(1, 1600);
        let h = h.clamp(1, 1200);
        CanvasState { node, w, h, px: vec![0; (w * h) as usize], gl: None }
    }
    pub fn resize(&mut self, w: i32, h: i32) {
        let w = w.clamp(1, 1600);
        let h = h.clamp(1, 1200);
        if w == self.w && h == self.h {
            return;
        }
        self.w = w;
        self.h = h;
        self.px = vec![0; (w * h) as usize];
        if let Some(gl) = self.gl.as_mut() {
            gl.resize(w, h);
        }
    }
}

#[derive(Clone, Debug)]
enum Seg2 {
    Move(f32, f32),
    Line(f32, f32),
    Close,
    Arc(f32, f32, f32, f32, f32),
}

pub struct Ctx2D {
    pub fill: String,
    pub fill_rgba: (u32, f32),
    pub stroke: String,
    pub stroke_rgba: (u32, f32),
    pub line_width: f32,
    pub font: String,
    pub global_alpha: f32,
    path: Vec<Seg2>,
    cur_pt: Option<(f32, f32)>,
}

impl Ctx2D {
    pub fn new() -> Ctx2D {
        Ctx2D {
            fill: "#000000".to_string(),
            fill_rgba: (0x000000, 1.0),
            stroke: "#000000".to_string(),
            stroke_rgba: (0x000000, 1.0),
            line_width: 1.0,
            font: "13px sans-serif".to_string(),
            global_alpha: 1.0,
            path: Vec::new(),
            cur_pt: None,
        }
    }
    fn fa(&self) -> (u32, f32) {
        let (c, a) = self.fill_rgba;
        (c, a * self.global_alpha.clamp(0.0, 1.0))
    }
    fn sa(&self) -> (u32, f32) {
        let (c, a) = self.stroke_rgba;
        (c, a * self.global_alpha.clamp(0.0, 1.0))
    }
    pub fn begin_path(&mut self) {
        self.path.clear();
        self.cur_pt = None;
    }
    pub fn move_to(&mut self, x: f32, y: f32) {
        self.path.push(Seg2::Move(x, y));
        self.cur_pt = Some((x, y));
    }
    pub fn line_to(&mut self, x: f32, y: f32) {
        self.path.push(Seg2::Line(x, y));
        self.cur_pt = Some((x, y));
    }
    pub fn close_path(&mut self) {
        self.path.push(Seg2::Close);
        self.cur_pt = None;
    }
    pub fn arc(&mut self, cx: f32, cy: f32, r: f32, a0: f32, a1: f32) {
        self.path.push(Seg2::Arc(cx, cy, r, a0, a1));
        self.cur_pt = Some((cx + r * a1.cos(), cy + r * a1.sin()));
    }
    pub fn fill_rect(&mut self, st: &mut CanvasState, x: f32, y: f32, w: f32, h: f32) {
        let (color, alpha) = self.fa();
        let x0 = x.min(x + w).floor() as i32;
        let x1 = x.max(x + w).ceil() as i32;
        let y0 = y.min(y + h).floor() as i32;
        let y1 = y.max(y + h).ceil() as i32;
        let (cw, ch) = (st.w, st.h);
        for py in y0.max(0)..y1.min(ch) {
            for px in x0.max(0)..x1.min(cw) {
                blend_px(&mut st.px, cw, ch, px, py, color, alpha);
            }
        }
    }
    pub fn clear_rect(&mut self, st: &mut CanvasState, x: f32, y: f32, w: f32, h: f32) {
        let x0 = x.min(x + w).floor() as i32;
        let x1 = x.max(x + w).ceil() as i32;
        let y0 = y.min(y + h).floor() as i32;
        let y1 = y.max(y + h).ceil() as i32;
        for py in y0.max(0)..y1.min(st.h) {
            for px in x0.max(0)..x1.min(st.w) {
                let idx = (py * st.w + px) as usize;
                if idx < st.px.len() {
                    st.px[idx] = 0;
                }
            }
        }
    }
    pub fn stroke_rect(&mut self, st: &mut CanvasState, x: f32, y: f32, w: f32, h: f32) {
        let (color, alpha) = self.sa();
        let t = self.line_width.round().max(1.0) as i32;
        let x0 = x.min(x + w); let x1 = x.max(x + w);
        let y0 = y.min(y + h); let y1 = y.max(y + h);
        draw_thick_line(st, x0, y0, x1, y0, color, alpha, t);
        draw_thick_line(st, x0, y1, x1, y1, color, alpha, t);
        draw_thick_line(st, x0, y0, x0, y1, color, alpha, t);
        draw_thick_line(st, x1, y0, x1, y1, color, alpha, t);
    }
    fn polys(&self) -> Vec<Vec<(f32, f32)>> {
        let mut polys: Vec<Vec<(f32, f32)>> = Vec::new();
        let mut cur: Vec<(f32, f32)> = Vec::new();
        for seg in &self.path {
            match seg {
                Seg2::Move(x, y) => {
                    if cur.len() >= 2 {
                        polys.push(std::mem::take(&mut cur));
                    } else {
                        cur.clear();
                    }
                    cur.push((*x, *y));
                }
                Seg2::Line(x, y) => cur.push((*x, *y)),
                Seg2::Close => {
                    if let Some(&first) = cur.first() {
                        cur.push(first);
                    }
                    if cur.len() >= 2 {
                        polys.push(std::mem::take(&mut cur));
                    }
                }
                Seg2::Arc(cx, cy, r, a0, a1) => {
                    let sweep = a1 - a0;
                    if cur.is_empty() {
                        cur.push((*cx + r * a0.cos(), *cy + r * a0.sin()));
                    } else if let Some((px, py)) = self.cur_pt_for(seg) {
                        let _ = (px, py);
                    }
                    let steps = ((sweep.abs() / std::f32::consts::TAU) * 48.0).ceil().max(6.0) as i32;
                    for k in 0..=steps {
                        let a = a0 + sweep * k as f32 / steps as f32;
                        cur.push((cx + r * a.cos(), cy + r * a.sin()));
                    }
                }
            }
        }
        if cur.len() >= 2 {
            polys.push(cur);
        }
        polys
    }
    fn cur_pt_for(&self, _seg: &Seg2) -> Option<(f32, f32)> {
        self.cur_pt
    }
    pub fn fill(&mut self, st: &mut CanvasState) {
        let (color, alpha) = self.fa();
        for poly in self.polys() {
            fill_poly_px(st, &poly, color, alpha);
        }
    }
    pub fn stroke(&mut self, st: &mut CanvasState) {
        let (color, alpha) = self.sa();
        let t = self.line_width.round().max(1.0) as i32;
        let polys = self.polys();
        for poly in &polys {
            for i in 0..poly.len().saturating_sub(1) {
                draw_thick_line(st, poly[i].0, poly[i].1, poly[i + 1].0, poly[i + 1].1, color, alpha, t);
            }
        }
        // незамкнутые линии из Line-сегментов, не попавшие в полигоны
        let mut run: Vec<(f32, f32)> = Vec::new();
        for seg in &self.path {
            match seg {
                Seg2::Move(_, _) => run.clear(),
                Seg2::Line(x, y) => {
                    if run.is_empty() {
                        run.push((*x, *y));
                    } else {
                        let prev = *run.last().unwrap();
                        draw_thick_line(st, prev.0, prev.1, *x, *y, color, alpha, t);
                        run.push((*x, *y));
                    }
                }
                Seg2::Close => run.clear(),
                Seg2::Arc(cx, cy, r, a0, a1) => {
                    let sweep = a1 - a0;
                    let steps = ((sweep.abs() / std::f32::consts::TAU) * 48.0).ceil().max(6.0) as i32;
                    let mut prev = (*cx + r * a0.cos(), *cy + r * a0.sin());
                    for k in 1..=steps {
                        let a = a0 + sweep * k as f32 / steps as f32;
                        let p = (cx + r * a.cos(), cy + r * a.sin());
                        draw_thick_line(st, prev.0, prev.1, p.0, p.1, color, alpha, t);
                        prev = p;
                    }
                }
            }
        }
    }
}

fn fill_poly_px(st: &mut CanvasState, pts: &[(f32, f32)], color: u32, alpha: f32) {
    if pts.len() < 3 {
        return;
    }
    let (w, h) = (st.w, st.h);
    let miny = pts.iter().map(|p| p.1).fold(f32::INFINITY, f32::min).floor() as i32;
    let maxy = pts.iter().map(|p| p.1).fold(f32::NEG_INFINITY, f32::max).ceil() as i32;
    let n = pts.len();
    for y in miny.max(0)..=maxy.min(h - 1) {
        let fy = y as f32 + 0.5;
        let mut xs: Vec<f32> = Vec::new();
        for i in 0..n {
            let (x1, y1) = pts[i];
            let (x2, y2) = pts[(i + 1) % n];
            if (y1 <= fy && y2 > fy) || (y2 <= fy && y1 > fy) {
                let t = (fy - y1) / (y2 - y1);
                xs.push(x1 + (x2 - x1) * t);
            }
        }
        xs.sort_by(|a, b| a.partial_cmp(b).unwrap_or(std::cmp::Ordering::Equal));
        let mut k = 0;
        while k + 1 < xs.len() {
            let xa = xs[k].floor() as i32;
            let xb = xs[k + 1].ceil() as i32;
            for x in xa.max(0)..xb.min(w) {
                blend_px(&mut st.px, w, h, x, y, color, alpha);
            }
            k += 2;
        }
    }
}

fn draw_thick_line(st: &mut CanvasState, x0: f32, y0: f32, x1: f32, y1: f32, color: u32, alpha: f32, t: i32) {
    let (w, h) = (st.w, st.h);
    let dx = x1 - x0;
    let dy = y1 - y0;
    let steps = dx.abs().max(dy.abs()).ceil().clamp(1.0, 4096.0) as i32;
    let half = (t - 1) / 2;
    for i in 0..=steps {
        let tt = i as f32 / steps as f32;
        let x = (x0 + dx * tt).round() as i32;
        let y = (y0 + dy * tt).round() as i32;
        for oy in -half..=half {
            for ox in -half..=half {
                blend_px(&mut st.px, w, h, x + ox, y + oy, color, alpha);
            }
        }
    }
}

// ================================================================ лексер JS =

#[derive(Clone, Debug, PartialEq)]
pub enum Tok {
    Num(f64),
    Str(String),
    Ident(String),
    P(String),
    Eof,
}

fn is_p(t: &Tok, s: &str) -> bool {
    matches!(t, Tok::P(p) if p == s)
}

fn ident_is(t: &Tok, s: &str) -> bool {
    matches!(t, Tok::Ident(w) if w == s)
}

pub fn lex_js(src: &str) -> Vec<Tok> {
    let b: Vec<char> = src.chars().collect();
    let n = b.len();
    let mut out = Vec::new();
    let mut i = 0usize;
    while i < n {
        let c = b[i];
        if c.is_whitespace() {
            i += 1;
            continue;
        }
        // комментарии
        if c == '/' && i + 1 < n && b[i + 1] == '/' {
            while i < n && b[i] != '\n' {
                i += 1;
            }
            continue;
        }
        if c == '/' && i + 1 < n && b[i + 1] == '*' {
            i += 2;
            while i + 1 < n && !(b[i] == '*' && b[i + 1] == '/') {
                i += 1;
            }
            i = (i + 2).min(n);
            continue;
        }
        // строки
        if c == '"' || c == '\'' || c == '`' {
            let quote = c;
            i += 1;
            let mut s = String::new();
            while i < n && b[i] != quote {
                let ch = b[i];
                if ch == '\\' && i + 1 < n {
                    let e = b[i + 1];
                    i += 2;
                    match e {
                        'n' => s.push('\n'),
                        't' => s.push('\t'),
                        'r' => s.push('\r'),
                        '0' => s.push('\0'),
                        'b' => s.push('\u{8}'),
                        'f' => s.push('\u{c}'),
                        'v' => s.push('\u{b}'),
                        '\\' => s.push('\\'),
                        '\'' => s.push('\''),
                        '"' => s.push('"'),
                        '`' => s.push('`'),
                        'x' if i + 1 < n => {
                            let hex: String = b[i..(i + 2).min(n)].iter().collect();
                            if let Ok(v) = u32::from_str_radix(&hex, 16) {
                                if let Some(ch2) = char::from_u32(v) {
                                    s.push(ch2);
                                }
                            }
                            i += 2;
                        }
                        'u' if i + 3 < n => {
                            let hex: String = b[i..i + 4].iter().collect();
                            if let Ok(v) = u32::from_str_radix(&hex, 16) {
                                if let Some(ch2) = char::from_u32(v) {
                                    s.push(ch2);
                                }
                            }
                            i += 4;
                        }
                        'n' => s.push('\n'),
                        other => {
                            s.push('\\');
                            s.push(other);
                        }
                    }
                    continue;
                }
                if ch == '\n' && quote != '`' {
                    break;
                }
                s.push(ch);
                i += 1;
            }
            if i < n {
                i += 1;
            }
            out.push(Tok::Str(s));
            continue;
        }
        // числа
        if c.is_ascii_digit() || (c == '.' && i + 1 < n && b[i + 1].is_ascii_digit()) {
            let s = i;
            if c == '0' && i + 1 < n && (b[i + 1] == 'x' || b[i + 1] == 'X') {
                i += 2;
                while i < n && b[i].is_ascii_hexdigit() {
                    i += 1;
                }
                let hex: String = b[s + 2..i].iter().collect();
                out.push(Tok::Num(u64::from_str_radix(&hex, 16).map(|v| v as f64).unwrap_or(0.0)));
                continue;
            }
            i += 1;
            while i < n && (b[i].is_ascii_digit() || b[i] == '.' || b[i] == '_') {
                if b[i] == '_' {
                    i += 1;
                    continue;
                }
                i += 1;
            }
            if i < n && (b[i] == 'e' || b[i] == 'E') {
                let mut j = i + 1;
                if j < n && (b[j] == '+' || b[j] == '-') {
                    j += 1;
                }
                if j < n && b[j].is_ascii_digit() {
                    i = j;
                    while i < n && b[i].is_ascii_digit() {
                        i += 1;
                    }
                }
            }
            let raw: String = b[s..i].iter().filter(|c| **c != '_').collect();
            out.push(Tok::Num(raw.parse::<f64>().unwrap_or(0.0)));
            continue;
        }
        // идентификаторы
        if c.is_alphabetic() || c == '_' || c == '$' {
            let s = i;
            i += 1;
            while i < n && (b[i].is_alphanumeric() || b[i] == '_' || b[i] == '$') {
                i += 1;
            }
            out.push(Tok::Ident(b[s..i].iter().collect()));
            continue;
        }
        // операторы
        let mut matched = false;
        for op in ["===", "!==", ">>>", "**=", "...", "=>", "==", "!=", "<=", ">=", "&&", "||", "??", "++", "--", "+=", "-=", "*=", "/=", "%=", "**", "<<", ">>", "?."] {
            let oc: Vec<char> = op.chars().collect();
            if i + oc.len() <= n && b[i..i + oc.len()] == oc[..] {
                out.push(Tok::P(op.to_string()));
                i += oc.len();
                matched = true;
                break;
            }
        }
        if matched {
            continue;
        }
        out.push(Tok::P(c.to_string()));
        i += 1;
    }
    out.push(Tok::Eof);
    out
}

// ================================================================ TypeScript =

fn matching_tok(toks: &[Tok], open: usize, op: &str, cl: &str) -> Option<usize> {
    let mut depth = 0i32;
    let mut j = open;
    while j < toks.len() {
        if is_p(&toks[j], op) {
            depth += 1;
        } else if is_p(&toks[j], cl) {
            depth -= 1;
            if depth == 0 {
                return Some(j);
            }
        }
        j += 1;
    }
    None
}

fn strip_params(inner: &[Tok]) -> Vec<Tok> {
    let mut out: Vec<Tok> = Vec::new();
    let mut i = 0usize;
    let n = inner.len();
    while i < n {
        let t = &inner[i];
        if let Tok::Ident(w) = t {
            if matches!(w.as_str(), "public" | "private" | "protected" | "readonly") {
                i += 1;
                continue;
            }
        }
        if is_p(t, ".") && i + 2 < n && is_p(&inner[i + 1], ".") && is_p(&inner[i + 2], ".") {
            out.push(Tok::P("...".to_string()));
            i += 3;
            continue;
        }
        if let Tok::Ident(name) = t {
            let prev_ok = out.is_empty() || matches!(out.last(), Some(Tok::P(p)) if p == "," || p == "...");
            if prev_ok {
                out.push(Tok::Ident(name.clone()));
                i += 1;
                if matches!(inner.get(i), Some(Tok::P(p)) if p == "?") {
                    i += 1;
                }
                if matches!(inner.get(i), Some(Tok::P(p)) if p == ":") {
                    i += 1;
                    let mut depth = 0i32;
                    while i < n {
                        let p = match &inner[i] {
                            Tok::P(p) => p.as_str(),
                            _ => "",
                        };
                        if depth == 0 && (p == "," || p == "=") {
                            break;
                        }
                        match p {
                            "(" | "[" | "{" | "<" => depth += 1,
                            ")" | "]" | "}" | ">" => depth -= 1,
                            _ => {}
                        }
                        i += 1;
                    }
                }
                continue;
            }
        }
        out.push(t.clone());
        i += 1;
    }
    out
}

/// Снимает типы TypeScript с потока токенов (интерфейсы, type, enum, аннотации, as, generics).
pub fn strip_ts(toks: Vec<Tok>) -> Vec<Tok> {
    let n = toks.len();
    let mut out: Vec<Tok> = Vec::with_capacity(n);
    let mut i = 0usize;
    while i < n {
        let t = &toks[i];
        if let Tok::Ident(w) = t {
            match w.as_str() {
                "interface" if matches!(toks.get(i + 1), Some(Tok::Ident(_))) && matches!(toks.get(i + 2), Some(Tok::P(p)) if p == "{") => {
                    let mut j = i + 2;
                    let mut depth = 0i32;
                    while j < n {
                        if is_p(&toks[j], "{") {
                            depth += 1;
                        } else if is_p(&toks[j], "}") {
                            depth -= 1;
                            if depth == 0 {
                                j += 1;
                                break;
                            }
                        }
                        j += 1;
                    }
                    i = j;
                    continue;
                }
                "type" if matches!(toks.get(i + 1), Some(Tok::Ident(_))) && matches!(toks.get(i + 2), Some(Tok::P(p)) if p == "=" || p == "<") => {
                    let mut j = i + 2;
                    let mut depth = 0i32;
                    while j < n {
                        let p = match &toks[j] {
                            Tok::P(p) => p.as_str(),
                            _ => "",
                        };
                        match p {
                            "{" | "(" | "[" | "<" => depth += 1,
                            "}" | ")" | "]" | ">" => depth -= 1,
                            ";" if depth <= 0 => {
                                j += 1;
                                break;
                            }
                            _ => {}
                        }
                        j += 1;
                    }
                    i = j;
                    continue;
                }
                "enum" if matches!(toks.get(i + 1), Some(Tok::Ident(_))) && matches!(toks.get(i + 2), Some(Tok::P(p)) if p == "{") => {
                    let name = match &toks[i + 1] {
                        Tok::Ident(s) => s.clone(),
                        _ => String::new(),
                    };
                    let mut j = i + 3;
                    let mut depth = 1i32;
                    let mut members: Vec<(String, Option<f64>)> = Vec::new();
                    let mut cur_name: Option<String> = None;
                    let mut cur_val: Option<f64> = None;
                    let mut seen_eq = false;
                    while j < n && depth > 0 {
                        match &toks[j] {
                            Tok::P(p) if p == "{" => depth += 1,
                            Tok::P(p) if p == "}" => {
                                depth -= 1;
                                if depth == 0 {
                                    if let Some(nm) = cur_name.take() {
                                        members.push((nm, cur_val.take()));
                                    }
                                    j += 1;
                                    break;
                                }
                            }
                            Tok::P(p) if p == "," && depth == 1 => {
                                if let Some(nm) = cur_name.take() {
                                    members.push((nm, cur_val.take()));
                                }
                                seen_eq = false;
                            }
                            Tok::P(p) if p == "=" && depth == 1 => seen_eq = true,
                            Tok::Ident(s) if depth == 1 && cur_name.is_none() => {
                                cur_name = Some(s.clone());
                                seen_eq = false;
                            }
                            Tok::Num(v) if depth == 1 && seen_eq => cur_val = Some(*v),
                            _ => {}
                        }
                        j += 1;
                    }
                    out.push(Tok::Ident("var".to_string()));
                    out.push(Tok::Ident(name));
                    out.push(Tok::P("=".to_string()));
                    out.push(Tok::P("{".to_string()));
                    let mut next = 0.0f64;
                    for (k, (nm, val)) in members.iter().enumerate() {
                        if k > 0 {
                            out.push(Tok::P(",".to_string()));
                        }
                        let v = val.unwrap_or(next);
                        next = v + 1.0;
                        out.push(Tok::Ident(nm.clone()));
                        out.push(Tok::P(":".to_string()));
                        out.push(Tok::Num(v));
                    }
                    out.push(Tok::P("}".to_string()));
                    out.push(Tok::P(";".to_string()));
                    i = j;
                    continue;
                }
                "import" => {
                    let mut j = i;
                    while j < n && !is_p(&toks[j], ";") && !is_p(&toks[j], "}") {
                        if is_p(&toks[j], "{") {
                            if let Some(c) = matching_tok(&toks, j, "{", "}") {
                                j = c;
                            }
                        }
                        j += 1;
                    }
                    while j < n && !is_p(&toks[j], ";") {
                        j += 1;
                    }
                    i = (j + 1).min(n);
                    continue;
                }
                "export" => {
                    i += 1;
                    if ident_is(toks.get(i).unwrap_or(&Tok::Eof), "default") {
                        i += 1;
                    }
                    continue;
                }
                "declare" | "abstract" | "readonly" | "public" | "private" | "protected" | "override" | "satisfies" | "namespace" => {
                    i += 1;
                    continue;
                }
                "async" if ident_is(toks.get(i + 1).unwrap_or(&Tok::Eof), "function") => {
                    i += 1;
                    continue;
                }
                _ => {}
            }
        }
        if let Tok::P(p) = t {
            if p == "?." {
                out.push(Tok::P(".".to_string()));
                i += 1;
                continue;
            }
        }
        // список параметров функции или стрелочной функции
        if is_p(t, "(") {
            let close = matching_tok(&toks, i, "(", ")");
            if let Some(c) = close {
                let prev = if i > 0 { Some(&toks[i - 1]) } else { None };
                let next_after = toks.get(c + 1);
                let prev_prev = if i > 1 { Some(&toks[i - 2]) } else { None };
                let is_params = match prev {
                    Some(Tok::Ident(w)) => {
                        w == "function"
                            || ident_is(prev_prev.unwrap_or(&Tok::Eof), "function")
                            || w == "catch"
                            || matches!(next_after, Some(Tok::P(p2)) if p2 == "=>" || p2 == ":")
                    }
                    _ => matches!(next_after, Some(Tok::P(p2)) if p2 == "=>" || p2 == ":"),
                };
                if is_params {
                    out.push(Tok::P("(".to_string()));
                    out.extend(strip_params(&toks[i + 1..c]));
                    out.push(Tok::P(")".to_string()));
                    i = c + 1;
                    if matches!(toks.get(i), Some(Tok::P(p2)) if p2 == ":") {
                        let mut j = i + 1;
                        let mut depth = 0i32;
                        while j < n {
                            let p = match &toks[j] {
                                Tok::P(p) => p.as_str(),
                                _ => "",
                            };
                            if depth == 0 && (p == "{" || p == "=>") {
                                break;
                            }
                            match p {
                                "(" | "[" | "<" | "{" => depth += 1,
                                ")" | "]" | ">" | "}" => depth -= 1,
                                _ => {}
                            }
                            j += 1;
                        }
                        i = j;
                    }
                    continue;
                }
            }
        }
        // объявления let/const/var с аннотациями
        if let Tok::Ident(w) = t {
            if w == "let" || w == "const" || w == "var" {
                out.push(t.clone());
                i += 1;
                while i < n {
                    if let Tok::Ident(name) = &toks[i] {
                        out.push(Tok::Ident(name.clone()));
                        i += 1;
                        if matches!(toks.get(i), Some(Tok::P(p)) if p == "?") {
                            i += 1;
                        }
                        if matches!(toks.get(i), Some(Tok::P(p)) if p == ":") {
                            i += 1;
                            let mut depth = 0i32;
                            while i < n {
                                let p = match &toks[i] {
                                    Tok::P(p) => p.as_str(),
                                    _ => "",
                                };
                                if depth == 0 && matches!(p, "=" | "," | ";" | ")" | "=>") {
                                    break;
                                }
                                if depth == 0 {
                                    if let Tok::Ident(ww) = &toks[i] {
                                        if ww == "in" || ww == "of" {
                                            break;
                                        }
                                    }
                                }
                                match p {
                                    "(" | "[" | "{" | "<" => depth += 1,
                                    ")" | "]" | "}" | ">" => depth -= 1,
                                    _ => {}
                                }
                                i += 1;
                            }
                        }
                        if matches!(toks.get(i), Some(Tok::P(p)) if p == "=") {
                            out.push(Tok::P("=".to_string()));
                            i += 1;
                            let mut depth = 0i32;
                            // копируем инициализатор до , ; ) in of (обрабатывая as)
                            let mut sub: Vec<Tok> = Vec::new();
                            while i < n {
                                let p = match &toks[i] {
                                    Tok::P(p) => p.as_str(),
                                    _ => "",
                                };
                                if depth == 0 && (p == "," || p == ";" || p == ")") {
                                    break;
                                }
                                if depth == 0 {
                                    if let Tok::Ident(ww) = &toks[i] {
                                        if ww == "in" || ww == "of" {
                                            break;
                                        }
                                        if ww == "as" {
                                            i += 1;
                                            while i < n {
                                                let q = match &toks[i] { Tok::P(q) => q.as_str(), _ => "" };
                                                if matches!(q, "," | ";" | ")" | "]" | "}" | "=" | "+" | "-" | "*" | "/" | "%" | "&&" | "||" | "==" | "===" | "!=" | "!==" | ">" | "<=" | ">=" | "?" | ":" ) {
                                                    break;
                                                }
                                                if matches!(q, "(" | "[" | "{") { depth += 1; }
                                                if matches!(q, ")" | "]" | "}") { depth -= 1; }
                                                if depth == 0 && ident_is(&toks[i], "as") { break; }
                                                i += 1;
                                            }
                                            continue;
                                        }
                                    }
                                }
                                match p {
                                    "(" | "[" | "{" => depth += 1,
                                    ")" | "]" | "}" => depth -= 1,
                                    _ => {}
                                }
                                sub.push(toks[i].clone());
                                i += 1;
                            }
                            out.extend(sub);
                        }
                        if matches!(toks.get(i), Some(Tok::P(p)) if p == ",") {
                            out.push(Tok::P(",".to_string()));
                            i += 1;
                            continue;
                        }
                    }
                    break;
                }
                continue;
            }
        }
        // as Type
        if let Tok::Ident(w) = t {
            if w == "as" && !matches!(out.last(), Some(Tok::P(p)) if p == ".") {
                i += 1;
                let mut depth = 0i32;
                while i < n {
                    let q = match &toks[i] {
                        Tok::P(q) => q.as_str(),
                        _ => "",
                    };
                    if depth == 0 {
                        if matches!(q, "," | ";" | ")" | "]" | "}" | "=" | "+" | "-" | "*" | "/" | "%" | "&&" | "||" | "==" | "===" | "!=" | "!==" | ">" | "<=" | ">=" | "?" | ":" | "=>") {
                            break;
                        }
                        if ident_is(&toks[i], "as") {
                            break;
                        }
                    }
                    match q {
                        "(" | "[" | "{" | "<" => depth += 1,
                        ")" | "]" | "}" | ">" => depth -= 1,
                        _ => {}
                    }
                    i += 1;
                }
                continue;
            }
        }
        // non-null assertion x!
        if is_p(t, "!") {
            let prev_val = match out.last() {
                Some(Tok::Ident(_)) | Some(Tok::Num(_)) | Some(Tok::Str(_)) => true,
                Some(Tok::P(p)) => p == ")" || p == "]",
                _ => false,
            };
            let next_ok = matches!(toks.get(i + 1), Some(Tok::P(p)) if matches!(p.as_str(), "." | ";" | ")" | "," | "]" | "(" | "=" | "+" | "-" | "?" | ":" | "["));
            if prev_val && next_ok {
                i += 1;
                continue;
            }
        }
        // generic-параметры: foo<T>(...)
        if is_p(t, "<") && matches!(out.last(), Some(Tok::Ident(_))) {
            let mut j = i + 1;
            let mut depth = 1i32;
            let mut type_like = true;
            while j < n && depth > 0 {
                match &toks[j] {
                    Tok::P(p) if p == "<" => depth += 1,
                    Tok::P(p) if p == ">" => depth -= 1,
                    Tok::P(p) if matches!(p.as_str(), "," | "." | "[" | "]" | "{" | "}" | "(" | ")" | "|" | "&" | "=>" | "?" | ":" | ";") => {}
                    Tok::Ident(_) => {}
                    _ => {
                        type_like = false;
                        break;
                    }
                }
                j += 1;
            }
            if type_like && depth == 0 && matches!(toks.get(j), Some(Tok::P(p)) if p == "(") {
                i = j;
                continue;
            }
        }
        out.push(t.clone());
        i += 1;
    }
    out.push(Tok::Eof);
    out
}

// ================================================================ AST и парсер =

#[derive(Clone, Debug)]
pub enum Stmt {
    Expr(Expr),
    VarDecl(String, Vec<(String, Option<Expr>)>),
    FuncDecl(Rc<FuncDef>),
    Return(Option<Expr>),
    If(Expr, Box<Stmt>, Option<Box<Stmt>>),
    While(Expr, Box<Stmt>),
    DoWhile(Box<Stmt>, Expr),
    For(Option<Box<Stmt>>, Option<Expr>, Option<Expr>, Box<Stmt>),
    ForOf(String, Expr, Box<Stmt>),
    Block(Vec<Stmt>),
    Break,
    Continue,
    Throw(Expr),
    Try(Box<Stmt>, String, Box<Stmt>),
    Empty,
}

#[derive(Clone, Debug)]
pub enum Expr {
    Num(f64),
    Str(String),
    Bool(bool),
    Null,
    Undef,
    Ident(String),
    This,
    Array(Vec<Expr>),
    Object(Vec<(String, Expr)>),
    Func(Rc<FuncDef>),
    Unary(String, Box<Expr>),
    Update(String, Box<Expr>, bool),
    Bin(String, Box<Expr>, Box<Expr>),
    Logic(String, Box<Expr>, Box<Expr>),
    Assign(Option<String>, Box<Expr>, Box<Expr>),
    Cond(Box<Expr>, Box<Expr>, Box<Expr>),
    Call(Box<Expr>, Vec<Expr>),
    New(Box<Expr>, Vec<Expr>),
    Member(Box<Expr>, String),
    Index(Box<Expr>, Box<Expr>),
    Seq(Vec<Expr>),
    Spread(Box<Expr>),
}

#[derive(Clone, Debug)]
pub struct FuncDef {
    pub name: String,
    pub params: Vec<String>,
    pub body: Vec<Stmt>,
    pub arrow: bool,
}

fn tok_desc(t: &Tok) -> String {
    match t {
        Tok::Num(x) => format!("{}", x),
        Tok::Str(_) => "строка".to_string(),
        Tok::Ident(w) => format!("«{}»", w),
        Tok::P(p) => format!("«{}»", p),
        Tok::Eof => "конец".to_string(),
    }
}

pub struct Parser {
    t: Vec<Tok>,
    i: usize,
}

impl Parser {
    pub fn new(t: Vec<Tok>) -> Parser {
        Parser { t, i: 0 }
    }
    fn cur(&self) -> &Tok {
        self.t.get(self.i).unwrap_or(&Tok::Eof)
    }
    fn peek(&self, k: usize) -> &Tok {
        self.t.get(self.i + k).unwrap_or(&Tok::Eof)
    }
    fn bump(&mut self) -> Tok {
        let t = self.cur().clone();
        if self.i < self.t.len() {
            self.i += 1;
        }
        t
    }
    fn at_p(&self, s: &str) -> bool {
        is_p(self.cur(), s)
    }
    fn eat_p(&mut self, s: &str) -> bool {
        if self.at_p(s) {
            self.i += 1;
            true
        } else {
            false
        }
    }
    fn at_kw(&self, w: &str) -> bool {
        ident_is(self.cur(), w)
    }
    fn eat_kw(&mut self, w: &str) -> bool {
        if self.at_kw(w) {
            self.i += 1;
            true
        } else {
            false
        }
    }
    fn err(&self, msg: &str) -> String {
        format!("Синтаксис JS: {} (токен {})", msg, tok_desc(self.cur()))
    }
    fn expect_p(&mut self, s: &str) -> Result<(), String> {
        if self.eat_p(s) {
            Ok(())
        } else {
            Err(self.err(&format!("ожидалось «{}»", s)))
        }
    }
    fn expect_ident(&mut self) -> Result<String, String> {
        match self.bump() {
            Tok::Ident(s) => Ok(s),
            _ => Err(self.err("ожидался идентификатор")),
        }
    }

    pub fn parse_program(&mut self) -> Result<Vec<Stmt>, String> {
        let mut out = Vec::new();
        while !matches!(self.cur(), Tok::Eof) {
            if self.eat_p(";") {
                continue;
            }
            out.push(self.stmt()?);
        }
        Ok(out)
    }

    fn block_stmts(&mut self) -> Result<Vec<Stmt>, String> {
        self.expect_p("{")?;
        let mut list = Vec::new();
        while !self.at_p("}") && !matches!(self.cur(), Tok::Eof) {
            if self.eat_p(";") {
                continue;
            }
            list.push(self.stmt()?);
        }
        self.expect_p("}")?;
        Ok(list)
    }

    fn skip_block(&mut self) {
        if self.at_p("{") {
            if let Some(c) = matching_tok(&self.t, self.i, "{", "}") {
                self.i = c + 1;
            }
        }
    }

    fn parse_params(&mut self) -> Result<Vec<String>, String> {
        self.expect_p("(")?;
        let mut params = Vec::new();
        while !self.at_p(")") && !matches!(self.cur(), Tok::Eof) {
            self.eat_p("...");
            let n = self.expect_ident()?;
            params.push(n);
            if self.eat_p("=") {
                let _ = self.assign_expr()?;
            }
            if !self.eat_p(",") {
                break;
            }
        }
        self.expect_p(")")?;
        Ok(params)
    }

    fn parse_func_after_kw(&mut self) -> Result<FuncDef, String> {
        let name = if let Tok::Ident(s) = self.cur().clone() {
            self.i += 1;
            s
        } else {
            String::new()
        };
        let params = self.parse_params()?;
        let body = self.block_stmts()?;
        Ok(FuncDef { name, params, body, arrow: false })
    }

    fn parse_var(&mut self, kind: &str, eat_semi: bool) -> Result<Stmt, String> {
        let mut list = Vec::new();
        loop {
            if self.at_p("[") || self.at_p("{") {
                return Err(self.err("деструктуризация пока не поддерживается"));
            }
            let name = self.expect_ident()?;
            let mut init = None;
            if self.eat_p("=") {
                init = Some(self.assign_expr()?);
            }
            list.push((name, init));
            if !self.eat_p(",") {
                break;
            }
        }
        if eat_semi {
            self.eat_p(";");
        }
        Ok(Stmt::VarDecl(kind.to_string(), list))
    }

    fn stmt(&mut self) -> Result<Stmt, String> {
        if self.eat_p("{") {
            let mut list = Vec::new();
            while !self.at_p("}") && !matches!(self.cur(), Tok::Eof) {
                if self.eat_p(";") {
                    continue;
                }
                list.push(self.stmt()?);
            }
            self.expect_p("}")?;
            return Ok(Stmt::Block(list));
        }
        if self.at_kw("let") || self.at_kw("const") || self.at_kw("var") {
            let kind = match self.bump() {
                Tok::Ident(w) => w,
                _ => "var".to_string(),
            };
            return self.parse_var(&kind, true);
        }
        if self.eat_kw("function") {
            let def = self.parse_func_after_kw()?;
            return Ok(Stmt::FuncDecl(Rc::new(def)));
        }
        if self.at_kw("async") && ident_is(self.peek(1), "function") {
            self.i += 2;
            let def = self.parse_func_after_kw()?;
            return Ok(Stmt::FuncDecl(Rc::new(def)));
        }
        if self.at_kw("class") {
            self.i += 1;
            while !matches!(self.cur(), Tok::Eof) && !self.at_p("{") {
                self.i += 1;
            }
            self.skip_block();
            return Ok(Stmt::Empty);
        }
        if self.eat_kw("if") {
            self.expect_p("(")?;
            let c = self.assign_expr()?;
            self.expect_p(")")?;
            let t = Box::new(self.stmt()?);
            let e = if self.eat_kw("else") { Some(Box::new(self.stmt()?)) } else { None };
            return Ok(Stmt::If(c, t, e));
        }
        if self.eat_kw("while") {
            self.expect_p("(")?;
            let c = self.assign_expr()?;
            self.expect_p(")")?;
            let b = Box::new(self.stmt()?);
            return Ok(Stmt::While(c, b));
        }
        if self.eat_kw("do") {
            let b = Box::new(self.stmt()?);
            if !self.eat_kw("while") {
                return Err(self.err("ожидалось while после do"));
            }
            self.expect_p("(")?;
            let c = self.assign_expr()?;
            self.expect_p(")")?;
            self.semicolon();
            return Ok(Stmt::DoWhile(b, c));
        }
        if self.eat_kw("for") {
            self.expect_p("(")?;
            if self.at_kw("let") || self.at_kw("const") || self.at_kw("var") {
                let save = self.i;
                self.i += 1;
                if let Tok::Ident(name) = self.cur().clone() {
                    if ident_is(self.peek(1), "of") || ident_is(self.peek(1), "in") {
                        self.i += 2;
                        let iter = self.assign_expr()?;
                        self.expect_p(")")?;
                        let body = Box::new(self.stmt()?);
                        return Ok(Stmt::ForOf(name, iter, body));
                    }
                }
                self.i = save;
            }
            let init: Option<Box<Stmt>> = if self.at_p(";") {
                None
            } else if self.at_kw("let") || self.at_kw("const") || self.at_kw("var") {
                let kind = match self.bump() {
                    Tok::Ident(w) => w,
                    _ => "var".to_string(),
                };
                Some(Box::new(self.parse_var(&kind, false)?))
            } else {
                Some(Box::new(Stmt::Expr(self.assign_expr()?)))
            };
            self.expect_p(";")?;
            let cond = if self.at_p(";") { None } else { Some(self.assign_expr()?) };
            self.expect_p(";")?;
            let upd = if self.at_p(")") { None } else { Some(self.assign_expr()?) };
            self.expect_p(")")?;
            let body = Box::new(self.stmt()?);
            return Ok(Stmt::For(init, cond, upd, body));
        }
        if self.eat_kw("return") {
            if self.at_p(";") || self.at_p("}") || matches!(self.cur(), Tok::Eof) {
                self.eat_p(";");
                return Ok(Stmt::Return(None));
            }
            let e = self.assign_expr()?;
            self.semicolon();
            return Ok(Stmt::Return(Some(e)));
        }
        if self.eat_kw("break") {
            self.semicolon();
            return Ok(Stmt::Break);
        }
        if self.eat_kw("continue") {
            self.semicolon();
            return Ok(Stmt::Continue);
        }
        if self.eat_kw("throw") {
            let e = self.assign_expr()?;
            self.semicolon();
            return Ok(Stmt::Throw(e));
        }
        if self.eat_kw("try") {
            let tb = self.stmt()?;
            let mut cname = "e".to_string();
            let cb = if self.eat_kw("catch") {
                if self.eat_p("(") {
                    cname = self.expect_ident()?;
                    self.expect_p(")")?;
                }
                self.stmt()?
            } else {
                Stmt::Empty
            };
            if self.eat_kw("finally") {
                let _ = self.stmt()?;
            }
            return Ok(Stmt::Try(Box::new(tb), cname, Box::new(cb)));
        }
        if self.eat_p(";") {
            return Ok(Stmt::Empty);
        }
        let e = self.assign_expr()?;
        self.semicolon();
        Ok(Stmt::Expr(e))
    }

    fn semicolon(&mut self) {
        self.eat_p(";");
    }

    fn arrow_body(&mut self) -> Result<Vec<Stmt>, String> {
        if self.at_p("{") {
            self.block_stmts()
        } else {
            let e = self.assign_expr()?;
            Ok(vec![Stmt::Return(Some(e))])
        }
    }

    fn assign_expr(&mut self) -> Result<Expr, String> {
        if let Tok::Ident(name) = self.cur().clone() {
            if is_p(self.peek(1), "=>") {
                self.i += 2;
                let body = self.arrow_body()?;
                return Ok(Expr::Func(Rc::new(FuncDef { name: String::new(), params: vec![name], body, arrow: true })));
            }
        }
        if self.at_p("(") {
            if let Some(c) = matching_tok(&self.t, self.i, "(", ")") {
                if is_p(self.t.get(c + 1).unwrap_or(&Tok::Eof), "=>") {
                    self.i += 1;
                    let mut params = Vec::new();
                    while !self.at_p(")") && !matches!(self.cur(), Tok::Eof) {
                        if let Tok::Ident(s) = self.bump() {
                            params.push(s);
                        }
                        if !self.eat_p(",") {
                            break;
                        }
                    }
                    self.expect_p(")")?;
                    self.expect_p("=>")?;
                    let body = self.arrow_body()?;
                    return Ok(Expr::Func(Rc::new(FuncDef { name: String::new(), params, body, arrow: true })));
                }
            }
        }
        let left = self.cond_expr()?;
        let op = match self.cur() {
            Tok::P(p) if matches!(p.as_str(), "=" | "+=" | "-=" | "*=" | "/=" | "%=" | "**=") => Some(p.clone()),
            _ => None,
        };
        if let Some(op) = op {
            self.i += 1;
            let right = self.assign_expr()?;
            let aop = if op == "=" { None } else { Some(op[..op.len() - 1].to_string()) };
            return Ok(Expr::Assign(aop, Box::new(left), Box::new(right)));
        }
        Ok(left)
    }

    fn cond_expr(&mut self) -> Result<Expr, String> {
        let c = self.binary(0)?;
        if self.eat_p("?") {
            let a = self.assign_expr()?;
            self.expect_p(":")?;
            let b = self.assign_expr()?;
            return Ok(Expr::Cond(Box::new(c), Box::new(a), Box::new(b)));
        }
        Ok(c)
    }

    fn bin_prec(op: &Tok) -> Option<(u8, bool)> {
        if let Tok::P(p) = op {
            let v = match p.as_str() {
                "||" | "??" => (1, true),
                "&&" => (2, true),
                "|" => (3, false),
                "^" => (4, false),
                "&" => (5, false),
                "==" | "!=" | "===" | "!==" => (6, false),
                "<" | ">" | "<=" | ">=" => (7, false),
                "<<" | ">>" | ">>>" => (9, false),
                "+" | "-" => (10, false),
                "*" | "/" | "%" => (11, false),
                "**" => (12, false),
                _ => return None,
            };
            Some(v)
        } else {
            None
        }
    }

    fn binary(&mut self, min_prec: u8) -> Result<Expr, String> {
        let mut left = self.unary()?;
        loop {
            let (prec, logic) = match Self::bin_prec(self.cur()) {
                Some(v) if v.0 >= min_prec => v,
                _ => break,
            };
            let ops = match self.bump() {
                Tok::P(p) => p,
                _ => break,
            };
            let right = self.binary(if ops == "**" { prec } else { prec + 1 })?;
            left = if logic {
                Expr::Logic(ops, Box::new(left), Box::new(right))
            } else {
                Expr::Bin(ops, Box::new(left), Box::new(right))
            };
        }
        Ok(left)
    }

    fn unary(&mut self) -> Result<Expr, String> {
        if let Tok::P(p) = self.cur().clone() {
            match p.as_str() {
                "!" | "-" | "+" | "~" => {
                    self.i += 1;
                    let e = self.unary()?;
                    return Ok(Expr::Unary(p, Box::new(e)));
                }
                "++" | "--" => {
                    self.i += 1;
                    let e = self.unary()?;
                    return Ok(Expr::Update(p, Box::new(e), true));
                }
                _ => {}
            }
        }
        if self.at_kw("typeof") || self.at_kw("void") || self.at_kw("delete") {
            let op = match self.bump() {
                Tok::Ident(w) => w,
                _ => String::new(),
            };
            let e = self.unary()?;
            return Ok(Expr::Unary(op, Box::new(e)));
        }
        if self.eat_kw("await") {
            return self.unary();
        }
        if self.eat_kw("new") {
            let callee = self.unary()?;
            return Ok(match callee {
                Expr::Call(f, args) => Expr::New(f, args),
                other => Expr::New(Box::new(other), Vec::new()),
            });
        }
        self.postfix()
    }

    fn postfix(&mut self) -> Result<Expr, String> {
        let mut e = self.primary()?;
        loop {
            if self.eat_p(".") {
                let name = match self.bump() {
                    Tok::Ident(s) => s,
                    _ => return Err(self.err("ожидалось имя свойства после «.»")),
                };
                e = Expr::Member(Box::new(e), name);
            } else if self.eat_p("[") {
                let idx = self.assign_expr()?;
                self.expect_p("]")?;
                e = Expr::Index(Box::new(e), Box::new(idx));
            } else if self.eat_p("(") {
                let mut args = Vec::new();
                while !self.at_p(")") {
                    if self.eat_p("...") {
                        args.push(Expr::Spread(Box::new(self.assign_expr()?)));
                    } else {
                        args.push(self.assign_expr()?);
                    }
                    if !self.eat_p(",") {
                        break;
                    }
                }
                self.expect_p(")")?;
                e = Expr::Call(Box::new(e), args);
            } else if self.at_p("++") || self.at_p("--") {
                let op = match self.bump() {
                    Tok::P(p) => p,
                    _ => String::new(),
                };
                e = Expr::Update(op, Box::new(e), false);
            } else {
                break;
            }
        }
        Ok(e)
    }

    fn primary(&mut self) -> Result<Expr, String> {
        let t = self.cur().clone();
        match t {
            Tok::Num(x) => {
                self.i += 1;
                Ok(Expr::Num(x))
            }
            Tok::Str(s) => {
                self.i += 1;
                Ok(Expr::Str(s))
            }
            Tok::Ident(w) => {
                self.i += 1;
                match w.as_str() {
                    "true" => Ok(Expr::Bool(true)),
                    "false" => Ok(Expr::Bool(false)),
                    "null" => Ok(Expr::Null),
                    "undefined" => Ok(Expr::Undef),
                    "this" => Ok(Expr::This),
                    "function" => {
                        let def = self.parse_func_after_kw()?;
                        Ok(Expr::Func(Rc::new(def)))
                    }
                    "async" if self.at_kw("function") => {
                        self.i += 1;
                        let def = self.parse_func_after_kw()?;
                        Ok(Expr::Func(Rc::new(def)))
                    }
                    "class" => {
                        while !matches!(self.cur(), Tok::Eof) && !self.at_p("{") {
                            self.i += 1;
                        }
                        self.skip_block();
                        Ok(Expr::Undef)
                    }
                    _ => Ok(Expr::Ident(w)),
                }
            }
            Tok::P(p) if p == "(" => {
                self.i += 1;
                let mut items = Vec::new();
                items.push(self.assign_expr()?);
                while self.eat_p(",") {
                    items.push(self.assign_expr()?);
                }
                self.expect_p(")")?;
                if items.len() == 1 {
                    Ok(items.pop().unwrap())
                } else {
                    Ok(Expr::Seq(items))
                }
            }
            Tok::P(p) if p == "[" => {
                self.i += 1;
                let mut items = Vec::new();
                while !self.at_p("]") && !matches!(self.cur(), Tok::Eof) {
                    if self.eat_p(",") {
                        items.push(Expr::Undef);
                        continue;
                    }
                    if self.eat_p("...") {
                        items.push(Expr::Spread(Box::new(self.assign_expr()?)));
                    } else {
                        items.push(self.assign_expr()?);
                    }
                    if !self.eat_p(",") {
                        break;
                    }
                }
                self.expect_p("]")?;
                Ok(Expr::Array(items))
            }
            Tok::P(p) if p == "{" => {
                self.i += 1;
                let mut props = Vec::new();
                while !self.at_p("}") && !matches!(self.cur(), Tok::Eof) {
                    if self.eat_p("...") {
                        props.push(("...".to_string(), self.assign_expr()?));
                        if !self.eat_p(",") {
                            break;
                        }
                        continue;
                    }
                    let key = match self.bump() {
                        Tok::Ident(s) => s,
                        Tok::Str(s) => s,
                        Tok::Num(x) => format!("{}", x),
                        _ => return Err(self.err("ожидался ключ объекта")),
                    };
                    if self.eat_p(":") {
                        let v = self.assign_expr()?;
                        props.push((key, v));
                    } else if self.at_p("(") {
                        // метод объекта { foo() { ... } }
                        let params = self.parse_params()?;
                        let body = self.block_stmts()?;
                        props.push((key.clone(), Expr::Func(Rc::new(FuncDef { name: key, params, body, arrow: false }))));
                    } else {
                        props.push((key.clone(), Expr::Ident(key)));
                    }
                    if !self.eat_p(",") {
                        break;
                    }
                }
                self.expect_p("}")?;
                Ok(Expr::Object(props))
            }
            _ => Err(self.err("неожиданный токен")),
        }
    }
}

// ================================================================ значения JS =

pub struct Obj {
    pub props: Vec<(String, Val)>,
}

impl Obj {
    fn new() -> Obj {
        Obj { props: Vec::new() }
    }
    fn get(&self, k: &str) -> Option<Val> {
        self.props.iter().find(|(a, _)| a == k).map(|(_, v)| v.clone())
    }
    fn set(&mut self, k: &str, v: Val) {
        if let Some(p) = self.props.iter_mut().find(|(a, _)| a == k) {
            p.1 = v;
        } else {
            self.props.push((k.to_string(), v));
        }
    }
    fn del(&mut self, k: &str) {
        self.props.retain(|(a, _)| a != k);
    }
}

pub type ObjRef = Rc<RefCell<Obj>>;

pub struct ClosureVal {
    pub def: Rc<FuncDef>,
    pub env: Env,
}

pub struct NativeVal {
    pub id: &'static str,
    pub data: Option<Rc<str>>,
}

#[derive(Clone)]
pub enum Val {
    Undef,
    Null,
    Bool(bool),
    Num(f64),
    Str(Rc<String>),
    Arr(Rc<RefCell<Vec<Val>>>),
    Obj(ObjRef),
    Func(Rc<ClosureVal>),
    Native(Rc<NativeVal>),
    Elem(usize),
    Ctx2d(usize),
    WebGl(usize),
    Shader(usize, u32),
    Program(usize, u32),
    Loc(Rc<String>),
}

fn sv(s: &str) -> Val {
    Val::Str(Rc::new(s.to_string()))
}
fn native(id: &'static str) -> Val {
    Val::Native(Rc::new(NativeVal { id, data: None }))
}
fn nmethod(id: &'static str, name: &str) -> Val {
    Val::Native(Rc::new(NativeVal { id, data: Some(Rc::from(name)) }))
}
fn new_obj() -> ObjRef {
    Rc::new(RefCell::new(Obj::new()))
}
fn new_arr(items: Vec<Val>) -> Val {
    Val::Arr(Rc::new(RefCell::new(items)))
}

fn truthy(v: &Val) -> bool {
    match v {
        Val::Undef | Val::Null => false,
        Val::Bool(b) => *b,
        Val::Num(x) => *x != 0.0 && !x.is_nan(),
        Val::Str(s) => !s.is_empty(),
        _ => true,
    }
}

fn num_str(x: f64) -> String {
    if x.is_nan() {
        "NaN".to_string()
    } else if x.is_infinite() {
        if x > 0.0 { "Infinity".to_string() } else { "-Infinity".to_string() }
    } else if x == x.trunc() && x.abs() < 1e15 {
        format!("{}", x as i64)
    } else {
        let s = format!("{:.6}", x);
        let t = s.trim_end_matches('0').trim_end_matches('.').to_string();
        t
    }
}

fn val_to_str(v: &Val) -> String {
    match v {
        Val::Undef => "undefined".to_string(),
        Val::Null => "null".to_string(),
        Val::Bool(b) => if *b { "true".to_string() } else { "false".to_string() },
        Val::Num(x) => num_str(*x),
        Val::Str(s) => (**s).clone(),
        Val::Arr(a) => a.borrow().iter().map(|x| if matches!(x, Val::Undef | Val::Null) { String::new() } else { val_to_str(x) }).collect::<Vec<_>>().join(","),
        Val::Obj(_) => "[object Object]".to_string(),
        Val::Func(_) | Val::Native(_) => "function".to_string(),
        Val::Elem(n) => format!("[object {}]", match n { _ => "HTMLElement" }),
        Val::Ctx2d(_) => "[object CanvasRenderingContext2D]".to_string(),
        Val::WebGl(_) => "[object WebGLRenderingContext]".to_string(),
        Val::Shader(_, _) => "[object WebGLShader]".to_string(),
        Val::Program(_, _) => "[object WebGLProgram]".to_string(),
        Val::Loc(s) => (**s).clone(),
    }
}

fn to_num(v: &Val) -> f64 {
    match v {
        Val::Num(x) => *x,
        Val::Bool(b) => if *b { 1.0 } else { 0.0 },
        Val::Null => 0.0,
        Val::Undef => f64::NAN,
        Val::Str(s) => s.trim().parse::<f64>().unwrap_or(0.0),
        _ => f64::NAN,
    }
}

fn val_typeof(v: &Val) -> &'static str {
    match v {
        Val::Undef => "undefined",
        Val::Null => "object",
        Val::Bool(_) => "boolean",
        Val::Num(_) => "number",
        Val::Str(_) => "string",
        Val::Func(_) | Val::Native(_) => "function",
        _ => "object",
    }
}

fn strict_eq(a: &Val, b: &Val) -> bool {
    match (a, b) {
        (Val::Undef, Val::Undef) | (Val::Null, Val::Null) => true,
        (Val::Bool(x), Val::Bool(y)) => x == y,
        (Val::Num(x), Val::Num(y)) => x == y,
        (Val::Str(x), Val::Str(y)) => x == y,
        (Val::Elem(x), Val::Elem(y)) => x == y,
        (Val::Ctx2d(x), Val::Ctx2d(y)) => x == y,
        (Val::WebGl(x), Val::WebGl(y)) => x == y,
        (Val::Obj(x), Val::Obj(y)) => Rc::ptr_eq(x, y),
        (Val::Arr(x), Val::Arr(y)) => Rc::ptr_eq(x, y),
        (Val::Func(x), Val::Func(y)) => Rc::ptr_eq(x, y),
        (Val::Native(x), Val::Native(y)) => Rc::ptr_eq(x, y),
        _ => false,
    }
}

fn loose_eq(a: &Val, b: &Val) -> bool {
    match (a, b) {
        (Val::Num(_), Val::Str(_)) | (Val::Str(_), Val::Num(_)) => to_num(a) == to_num(b),
        (Val::Bool(_), _) | (_, Val::Bool(_)) => to_num(a) == to_num(b),
        (Val::Null, Val::Undef) | (Val::Undef, Val::Null) => true,
        _ => strict_eq(a, b),
    }
}

#[derive(Clone)]
pub struct Scope {
    vars: HashMap<String, Val>,
    parent: Option<Env>,
}

#[derive(Clone)]
pub struct Env(Rc<RefCell<Scope>>);

impl Env {
    pub fn new(parent: Option<Env>) -> Env {
        Env(Rc::new(RefCell::new(Scope { vars: HashMap::new(), parent })))
    }
    fn get(&self, name: &str) -> Option<Val> {
        let sc = self.0.borrow();
        if let Some(v) = sc.vars.get(name) {
            return Some(v.clone());
        }
        match &sc.parent {
            Some(p) => p.get(name),
            None => None,
        }
    }
    fn declare(&self, name: &str, v: Val) {
        self.0.borrow_mut().vars.insert(name.to_string(), v);
    }
    fn assign(&self, name: &str, v: Val) {
        let mut sc = self.0.borrow_mut();
        if sc.vars.contains_key(name) {
            sc.vars.insert(name.to_string(), v);
            return;
        }
        if let Some(p) = sc.parent.clone() {
            drop(sc);
            p.assign(name, v);
            return;
        }
        sc.vars.insert(name.to_string(), v);
    }
}

enum Flow {
    Normal,
    Return(Val),
    Break,
    Continue,
}

struct Timer {
    id: u32,
    func: Val,
    args: Vec<Val>,
    due: f64,
    interval: Option<f64>,
    canceled: bool,
}

// ================================================================ рантайм ====

pub struct WebRt {
    pub dom: Dom,
    pub canvases: Vec<CanvasState>,
    pub ctx2d: HashMap<usize, Ctx2D>,
    env: Env,
    globals: ObjRef,
    doc_obj: ObjRef,
    timers: Vec<Timer>,
    next_timer: u32,
    raf: Vec<Val>,
    start: Instant,
    pub logs: Vec<String>,
    pub notice: String,
    pub errors: Vec<String>,
    on_load: Vec<Val>,
    handlers: HashMap<(usize, String), Vec<Val>>,
    styles: HashMap<usize, ObjRef>,
    depth: usize,
    steps: u64,
    url: String,
}

impl WebRt {
    pub fn new(url: &str) -> WebRt {
        let env = Env::new(None);
        let mut rt = WebRt {
            dom: Dom::new(),
            canvases: Vec::new(),
            ctx2d: HashMap::new(),
            env,
            globals: new_obj(),
            doc_obj: new_obj(),
            timers: Vec::new(),
            next_timer: 1,
            raf: Vec::new(),
            start: Instant::now(),
            logs: Vec::new(),
            notice: String::new(),
            errors: Vec::new(),
            on_load: Vec::new(),
            handlers: HashMap::new(),
            styles: HashMap::new(),
            depth: 0,
            steps: 0,
            url: url.to_string(),
        };
        rt.init_globals();
        rt
    }

    pub fn now_ms(&self) -> f64 {
        self.start.elapsed().as_secs_f64() * 1000.0
    }

    fn report_error(&mut self, e: String) {
        if self.errors.len() < 8 {
            crate::klog(&format!("webjs: {}", e.slice_chars(200)));
        }
        if self.notice.is_empty() {
            self.notice = format!("JS: {}", e.slice_chars(140));
        }
        self.errors.push(e);
    }

    fn sync_canvases(&mut self) {
        let mut found: Vec<(usize, i32, i32)> = Vec::new();
        for (i, n) in self.dom.nodes.iter().enumerate() {
            if n.tag == "canvas" {
                let w = n.attr("width").and_then(|s| s.trim().parse::<i32>().ok()).unwrap_or(300);
                let h = n.attr("height").and_then(|s| s.trim().parse::<i32>().ok()).unwrap_or(150);
                found.push((i, w, h));
            }
        }
        for (node, w, h) in found {
            if !self.canvases.iter().any(|c| c.node == node) {
                self.canvases.push(CanvasState::new(node, w, h));
            }
        }
    }

    fn ensure_canvas(&mut self, node: usize) -> usize {
        if let Some(pos) = self.canvases.iter().position(|c| c.node == node) {
            return pos;
        }
        let (w, h) = self
            .dom
            .nodes
            .get(node)
            .map(|n| {
                (
                    n.attr("width").and_then(|s| s.trim().parse::<i32>().ok()).unwrap_or(300),
                    n.attr("height").and_then(|s| s.trim().parse::<i32>().ok()).unwrap_or(150),
                )
            })
            .unwrap_or((300, 150));
        self.canvases.push(CanvasState::new(node, w, h));
        self.canvases.len() - 1
    }

    fn collect_scripts(&self) -> Vec<(String, String)> {
        let mut out = Vec::new();
        for (i, n) in self.dom.nodes.iter().enumerate() {
            if n.tag == "script" {
                let typ = n.attr("type").unwrap_or("").to_lowercase();
                if typ == "module" || typ == "importmap" {
                    continue;
                }
                if n.attr("src").is_some() {
                    continue;
                }
                let code = self.dom.text_content(i);
                if !code.trim().is_empty() {
                    out.push((typ, code));
                }
            }
        }
        out
    }

    pub fn load(&mut self, html: &str) {
        self.dom = Dom::new();
        parse_html(html, &mut self.dom, 0);
        self.canvases.clear();
        self.ctx2d.clear();
        self.timers.clear();
        self.raf.clear();
        self.handlers.clear();
        self.styles.clear();
        self.logs.clear();
        self.errors.clear();
        self.notice.clear();
        self.on_load.clear();
        self.next_timer = 1;
        self.start = Instant::now();
        self.env = Env::new(None);
        self.globals = new_obj();
        self.doc_obj = new_obj();
        self.init_globals();
        self.sync_canvases();
        let scripts = self.collect_scripts();
        for (typ, code) in &scripts {
            let is_ts = typ.contains("typescript") || typ == "text/ts";
            if let Err(e) = self.run_script(code, is_ts) {
                self.report_error(e);
                break;
            }
        }
        let cbs = std::mem::take(&mut self.on_load);
        let win = self.window_val();
        for cb in cbs {
            if let Err(e) = self.call_value(&cb, win.clone(), Vec::new()) {
                self.report_error(e);
            }
        }
        self.dom.dirty = false;
    }

    pub fn run_script(&mut self, code: &str, is_ts: bool) -> Result<(), String> {
        let toks = lex_js(code);
        let toks = if is_ts { strip_ts(toks) } else { toks };
        let mut p = Parser::new(toks);
        let prog = p.parse_program()?;
        let env = self.env.clone();
        match self.exec_stmts(&prog, &env)? {
            Flow::Return(_) => {}
            _ => {}
        }
        Ok(())
    }

    pub fn serialize(&self) -> String {
        self.dom.serialize()
    }

    fn invoke_callback(&mut self, f: &Val, args: Vec<Val>) -> Result<(), String> {
        match f {
            Val::Str(code) => self.run_script(&code.clone(), false),
            other => {
                let win = self.window_val();
                self.call_value(other, win, args).map(|_| ())
            }
        }
    }

    /// Проверяет таймеры и requestAnimationFrame; true — страницу нужно перерисовать.
    pub fn tick(&mut self, now_ms: f64) -> bool {
        let mut changed = false;
        let mut ran = 0;
        loop {
            if ran >= 24 {
                break;
            }
            let pos = self.timers.iter().position(|t| !t.canceled && t.due <= now_ms);
            let Some(idx) = pos else { break };
            let (func, args) = {
                let t = &mut self.timers[idx];
                let f = t.func.clone();
                let a = t.args.clone();
                if let Some(iv) = t.interval {
                    t.due = now_ms + iv.max(1.0);
                } else {
                    t.canceled = true;
                }
                (f, a)
            };
            if let Err(e) = self.invoke_callback(&func, args) {
                self.report_error(e);
                break;
            }
            ran += 1;
            changed = true;
        }
        if self.timers.len() > 80 {
            self.timers.retain(|t| !t.canceled || t.interval.is_some());
        }
        if !self.raf.is_empty() {
            let cbs = std::mem::take(&mut self.raf);
            for cb in cbs {
                if let Err(e) = self.invoke_callback(&cb, vec![Val::Num(now_ms)]) {
                    self.report_error(e);
                    break;
                }
            }
            changed = true;
        }
        changed
    }

    /// Клик по узлу DOM (кнопка, ссылка js:, чекбокс): обработчики click и атрибут onclick.
    pub fn click_node(&mut self, node: usize) {
        if node >= self.dom.nodes.len() {
            return;
        }
        let tag = self.dom.nodes[node].tag.clone();
        if tag == "input" {
            let typ = self.dom.nodes[node].attr("type").unwrap_or("").to_lowercase();
            if typ == "checkbox" {
                if self.dom.nodes[node].attr("checked").is_some() {
                    self.dom.remove_attr(node, "checked");
                } else {
                    self.dom.set_attr(node, "checked", "");
                }
                self.dom.dirty = true;
            }
        }
        let ev = new_obj();
        ev.borrow_mut().set("target", Val::Elem(node));
        ev.borrow_mut().set("type", sv("click"));
        ev.borrow_mut().set("preventDefault", native("noop"));
        ev.borrow_mut().set("stopPropagation", native("noop"));
        let ev_val = Val::Obj(ev);
        let hs: Vec<Val> = self.handlers.get(&(node, "click".to_string())).cloned().unwrap_or_default();
        for h in hs {
            if matches!(h, Val::Null | Val::Undef) {
                continue;
            }
            if let Err(e) = self.call_value(&h, Val::Elem(node), vec![ev_val.clone()]) {
                self.report_error(e);
            }
        }
        let attr = self.dom.nodes.get(node).and_then(|n| n.attr("onclick")).map(|s| s.to_string());
        if let Some(code) = attr {
            if let Err(e) = self.run_script(&code, false) {
                self.report_error(e);
            }
        }
        let href = self.dom.nodes.get(node).and_then(|n| n.attr("href")).map(|s| s.to_string());
        if let Some(h) = href {
            let low = h.to_lowercase();
            if let Some(js) = low.strip_prefix("javascript:") {
                let _ = js;
                let code = h[11..].to_string();
                if let Err(e) = self.run_script(&code, false) {
                    self.report_error(e);
                }
            }
        }
        self.dom.dirty = true;
    }

    /// Пиксели canvas по id для отрисовки в браузере: (ширина, высота, цвета 0x00RRGGBB).
    pub fn canvas_pixels(&self, id: &str) -> Option<(i32, i32, &[u32])> {
        let node = self.dom.find_by_id(id)?;
        let st = self.canvases.iter().find(|c| c.node == node)?;
        if let Some(gl) = st.gl.as_ref() {
            return Some((gl.w, gl.h, &gl.color));
        }
        Some((st.w, st.h, &st.px))
    }
}

trait SliceChars {
    fn slice_chars(&self, n: usize) -> String;
}
impl SliceChars for String {
    fn slice_chars(&self, n: usize) -> String {
        self.chars().take(n).collect()
    }
}

impl WebRt {
    fn window_val(&self) -> Val {
        Val::Obj(self.globals.clone())
    }

    fn hoist(&mut self, stmts: &[Stmt], env: &Env) {
        for st in stmts {
            if let Stmt::FuncDecl(def) = st {
                let f = Val::Func(Rc::new(ClosureVal { def: def.clone(), env: env.clone() }));
                if !def.name.is_empty() {
                    env.declare(&def.name, f);
                }
            }
        }
    }

    fn exec_stmts(&mut self, stmts: &[Stmt], env: &Env) -> Result<Flow, String> {
        self.depth += 1;
        if self.depth > 120 {
            self.depth -= 1;
            return Err("слишком глубокая рекурсия".to_string());
        }
        self.hoist(stmts, env);
        let mut flow = Flow::Normal;
        for st in stmts {
            if matches!(st, Stmt::FuncDecl(_)) {
                continue;
            }
            match self.exec_stmt(st, env) {
                Ok(Flow::Normal) => {}
                Ok(f) => {
                    flow = f;
                    break;
                }
                Err(e) => {
                    self.depth -= 1;
                    return Err(e);
                }
            }
        }
        self.depth -= 1;
        Ok(flow)
    }

    fn exec_stmt(&mut self, st: &Stmt, env: &Env) -> Result<Flow, String> {
        match st {
            Stmt::Empty | Stmt::FuncDecl(_) => Ok(Flow::Normal),
            Stmt::Expr(e) => {
                self.eval_expr(e, env)?;
                Ok(Flow::Normal)
            }
            Stmt::VarDecl(_, list) => {
                for (name, init) in list {
                    let v = match init {
                        Some(e) => self.eval_expr(e, env)?,
                        None => Val::Undef,
                    };
                    env.declare(name, v);
                }
                Ok(Flow::Normal)
            }
            Stmt::Return(e) => {
                let v = match e {
                    Some(e) => self.eval_expr(e, env)?,
                    None => Val::Undef,
                };
                Ok(Flow::Return(v))
            }
            Stmt::Block(list) => {
                let child = Env::new(Some(env.clone()));
                self.exec_stmts(list, &child)
            }
            Stmt::If(c, t, e) => {
                let cond = self.eval_expr(c, env)?;
                if truthy(&cond) {
                    self.exec_stmt(t, env)
                } else if let Some(el) = e {
                    self.exec_stmt(el, env)
                } else {
                    Ok(Flow::Normal)
                }
            }
            Stmt::While(c, b) => {
                let mut it = 0u64;
                loop {
                    let cond = self.eval_expr(c, env)?;
                    if !truthy(&cond) {
                        break;
                    }
                    it += 1;
                    if it > 1_000_000 {
                        return Err("слишком долгий цикл while".to_string());
                    }
                    match self.exec_stmt(b, env)? {
                        Flow::Break => break,
                        Flow::Return(v) => return Ok(Flow::Return(v)),
                        _ => {}
                    }
                }
                Ok(Flow::Normal)
            }
            Stmt::DoWhile(b, c) => {
                let mut it = 0u64;
                loop {
                    match self.exec_stmt(b, env)? {
                        Flow::Break => break,
                        Flow::Return(v) => return Ok(Flow::Return(v)),
                        _ => {}
                    }
                    it += 1;
                    if it > 1_000_000 {
                        return Err("слишком долгий цикл do..while".to_string());
                    }
                    let cond = self.eval_expr(c, env)?;
                    if !truthy(&cond) {
                        break;
                    }
                }
                Ok(Flow::Normal)
            }
            Stmt::For(init, cond, upd, body) => {
                let child = Env::new(Some(env.clone()));
                if let Some(i) = init {
                    self.exec_stmt(i, &child)?;
                }
                let mut it = 0u64;
                loop {
                    if let Some(c) = cond {
                        let cv = self.eval_expr(c, &child)?;
                        if !truthy(&cv) {
                            break;
                        }
                    }
                    it += 1;
                    if it > 1_000_000 {
                        return Err("слишком долгий цикл for".to_string());
                    }
                    match self.exec_stmt(body, &child)? {
                        Flow::Break => break,
                        Flow::Return(v) => return Ok(Flow::Return(v)),
                        _ => {}
                    }
                    if let Some(u) = upd {
                        self.eval_expr(u, &child)?;
                    }
                }
                Ok(Flow::Normal)
            }
            Stmt::ForOf(name, iter, body) => {
                let it = self.eval_expr(iter, env)?;
                let items: Vec<Val> = match &it {
                    Val::Arr(a) => a.borrow().clone(),
                    Val::Str(s) => s.chars().map(|c| Val::Str(Rc::new(c.to_string()))).collect(),
                    Val::Obj(o) => o.borrow().props.iter().map(|(k, _)| sv(k)).collect(),
                    _ => Vec::new(),
                };
                let mut cnt = 0u64;
                for item in items {
                    let child = Env::new(Some(env.clone()));
                    child.declare(name, item);
                    match self.exec_stmt(body, &child)? {
                        Flow::Break => break,
                        Flow::Return(v) => return Ok(Flow::Return(v)),
                        _ => {}
                    }
                    cnt += 1;
                    if cnt > 100_000 {
                        return Err("слишком длинный цикл for..of".to_string());
                    }
                }
                Ok(Flow::Normal)
            }
            Stmt::Break => Ok(Flow::Break),
            Stmt::Continue => Ok(Flow::Continue),
            Stmt::Throw(e) => {
                let v = self.eval_expr(e, env)?;
                Err(format!("Исключение: {}", val_to_str(&v)))
            }
            Stmt::Try(tb, cname, cb) => match self.exec_stmt(tb, env) {
                Ok(f) => Ok(f),
                Err(msg) => {
                    let child = Env::new(Some(env.clone()));
                    child.declare(cname, Val::Str(Rc::new(msg)));
                    self.exec_stmt(cb, &child)
                }
            },
        }
    }

    fn eval_expr(&mut self, e: &Expr, env: &Env) -> Result<Val, String> {
        match e {
            Expr::Num(x) => Ok(Val::Num(*x)),
            Expr::Str(s) => Ok(Val::Str(Rc::new(s.clone()))),
            Expr::Bool(b) => Ok(Val::Bool(*b)),
            Expr::Null => Ok(Val::Null),
            Expr::Undef => Ok(Val::Undef),
            Expr::This => Ok(env.get("this").unwrap_or(Val::Undef)),
            Expr::Ident(name) => Ok(env.get(name).unwrap_or(Val::Undef)),
            Expr::Array(items) => {
                let mut out = Vec::new();
                for it in items {
                    match it {
                        Expr::Spread(inner) => {
                            let v = self.eval_expr(inner, env)?;
                            match v {
                                Val::Arr(a) => out.extend(a.borrow().iter().cloned()),
                                Val::Str(s) => out.extend(s.chars().map(|c| Val::Str(Rc::new(c.to_string())))),
                                Val::Obj(o) => out.extend(o.borrow().props.iter().map(|(_, pv)| pv.clone())),
                                _ => {}
                            }
                        }
                        other => out.push(self.eval_expr(other, env)?),
                    }
                }
                Ok(new_arr(out))
            }
            Expr::Object(props) => {
                let o = new_obj();
                for (k, ve) in props {
                    if k == "..." {
                        let v = self.eval_expr(ve, env)?;
                        if let Val::Obj(src) = v {
                            let pairs = src.borrow().props.clone();
                            for (pk, pv) in pairs {
                                o.borrow_mut().set(&pk, pv);
                            }
                        }
                        continue;
                    }
                    let v = self.eval_expr(ve, env)?;
                    o.borrow_mut().set(k, v);
                }
                Ok(Val::Obj(o))
            }
            Expr::Func(def) => Ok(Val::Func(Rc::new(ClosureVal { def: def.clone(), env: env.clone() }))),
            Expr::Unary(op, inner) => match op.as_str() {
                "typeof" => {
                    if let Expr::Ident(n) = &**inner {
                        if env.get(n).is_none() {
                            return Ok(sv("undefined"));
                        }
                    }
                    let v = self.eval_expr(inner, env)?;
                    Ok(sv(val_typeof(&v)))
                }
                "!" => {
                    let v = self.eval_expr(inner, env)?;
                    Ok(Val::Bool(!truthy(&v)))
                }
                "-" => {
                    let v = self.eval_expr(inner, env)?;
                    Ok(Val::Num(-to_num(&v)))
                }
                "+" => {
                    let v = self.eval_expr(inner, env)?;
                    Ok(Val::Num(to_num(&v)))
                }
                "~" => {
                    let v = self.eval_expr(inner, env)?;
                    Ok(Val::Num(!(to_num(&v) as i64) as f64))
                }
                "void" => {
                    self.eval_expr(inner, env)?;
                    Ok(Val::Undef)
                }
                "delete" => {
                    let _ = self.eval_expr(inner, env);
                    Ok(Val::Bool(true))
                }
                _ => Ok(Val::Undef),
            },
            Expr::Update(op, target, prefix) => {
                let old = self.eval_expr(target, env)?;
                let delta = if op == "++" { 1.0 } else { -1.0 };
                let newv = Val::Num(to_num(&old) + delta);
                self.assign_to(target, env, newv.clone())?;
                if *prefix {
                    Ok(newv)
                } else {
                    Ok(Val::Num(to_num(&old)))
                }
            }
            Expr::Bin(op, a, b) => {
                let av = self.eval_expr(a, env)?;
                let bv = self.eval_expr(b, env)?;
                self.bin_values(op, av, bv)
            }
            Expr::Logic(op, a, b) => {
                let av = self.eval_expr(a, env)?;
                match op.as_str() {
                    "&&" => {
                        if !truthy(&av) {
                            Ok(av)
                        } else {
                            self.eval_expr(b, env)
                        }
                    }
                    "||" => {
                        if truthy(&av) {
                            Ok(av)
                        } else {
                            self.eval_expr(b, env)
                        }
                    }
                    "??" => {
                        if matches!(av, Val::Undef | Val::Null) {
                            self.eval_expr(b, env)
                        } else {
                            Ok(av)
                        }
                    }
                    _ => Ok(av),
                }
            }
            Expr::Cond(c, a, b) => {
                let cv = self.eval_expr(c, env)?;
                if truthy(&cv) {
                    self.eval_expr(a, env)
                } else {
                    self.eval_expr(b, env)
                }
            }
            Expr::Assign(op, target, val) => {
                let mut v = self.eval_expr(val, env)?;
                if let Some(op) = op {
                    let old = self.eval_expr(target, env)?;
                    v = self.bin_values(op, old, v)?;
                }
                self.assign_to(target, env, v.clone())?;
                Ok(v)
            }
            Expr::Seq(items) => {
                let mut last = Val::Undef;
                for it in items {
                    last = self.eval_expr(it, env)?;
                }
                Ok(last)
            }
            Expr::Member(obj, name) => {
                let o = self.eval_expr(obj, env)?;
                Ok(self.get_prop(&o, name))
            }
            Expr::Index(obj, idx) => {
                let o = self.eval_expr(obj, env)?;
                let k = self.eval_expr(idx, env)?;
                Ok(self.get_index(&o, &k))
            }
            Expr::Call(callee, args) => {
                let (f, this) = match &**callee {
                    Expr::Member(obj, name) => {
                        let o = self.eval_expr(obj, env)?;
                        let f = self.get_prop(&o, name);
                        (f, o)
                    }
                    other => (self.eval_expr(other, env)?, Val::Undef),
                };
                let mut argv = Vec::new();
                for a in args {
                    match a {
                        Expr::Spread(inner) => {
                            let v = self.eval_expr(inner, env)?;
                            if let Val::Arr(arr) = v {
                                argv.extend(arr.borrow().iter().cloned());
                            }
                        }
                        other => argv.push(self.eval_expr(other, env)?),
                    }
                }
                self.call_value(&f, this, argv)
            }
            Expr::New(callee, args) => {
                let f = self.eval_expr(callee, env)?;
                let mut argv = Vec::new();
                for a in args {
                    argv.push(self.eval_expr(a, env)?);
                }
                match &f {
                    Val::Native(_) => self.call_value(&f, Val::Undef, argv),
                    Val::Func(_) => {
                        let obj = new_obj();
                        let this = Val::Obj(obj);
                        let r = self.call_value(&f, this.clone(), argv)?;
                        Ok(match r {
                            Val::Obj(_) | Val::Arr(_) | Val::Func(_) | Val::Native(_) => r,
                            _ => this,
                        })
                    }
                    _ => Err("new: значение не является конструктором".to_string()),
                }
            }
            Expr::Spread(inner) => self.eval_expr(inner, env),
        }
    }

    fn bin_values(&mut self, op: &str, a: Val, b: Val) -> Result<Val, String> {
        match op {
            "+" => {
                if matches!(a, Val::Str(_)) || matches!(b, Val::Str(_)) {
                    return Ok(Val::Str(Rc::new(format!("{}{}", val_to_str(&a), val_to_str(&b)))));
                }
                Ok(Val::Num(to_num(&a) + to_num(&b)))
            }
            "-" => Ok(Val::Num(to_num(&a) - to_num(&b))),
            "*" => Ok(Val::Num(to_num(&a) * to_num(&b))),
            "/" => {
                let x = to_num(&a);
                let y = to_num(&b);
                if y == 0.0 {
                    if x == 0.0 || x.is_nan() { Ok(Val::Num(f64::NAN)) } else if x > 0.0 { Ok(Val::Num(f64::INFINITY)) } else { Ok(Val::Num(f64::NEG_INFINITY)) }
                } else {
                    Ok(Val::Num(x / y))
                }
            }
            "%" => {
                let x = to_num(&a);
                let y = to_num(&b);
                if y == 0.0 { Ok(Val::Num(f64::NAN)) } else { Ok(Val::Num(x % y)) }
            }
            "**" => Ok(Val::Num(to_num(&a).powf(to_num(&b)))),
            "==" => Ok(Val::Bool(loose_eq(&a, &b))),
            "!=" => Ok(Val::Bool(!loose_eq(&a, &b))),
            "===" => Ok(Val::Bool(strict_eq(&a, &b))),
            "!==" => Ok(Val::Bool(!strict_eq(&a, &b))),
            "<" | ">" | "<=" | ">=" => {
                if let (Val::Str(x), Val::Str(y)) = (&a, &b) {
                    let ord = x.as_str().cmp(y.as_str());
                    return Ok(Val::Bool(match op {
                        "<" => ord.is_lt(),
                        ">" => ord.is_gt(),
                        "<=" => ord.is_le(),
                        _ => ord.is_ge(),
                    }));
                }
                let x = to_num(&a);
                let y = to_num(&b);
                if x.is_nan() || y.is_nan() {
                    return Ok(Val::Bool(false));
                }
                Ok(Val::Bool(match op {
                    "<" => x < y,
                    ">" => x > y,
                    "<=" => x <= y,
                    _ => x >= y,
                }))
            }
            "&" => Ok(Val::Num(((to_num(&a) as i64) & (to_num(&b) as i64)) as f64)),
            "|" => Ok(Val::Num(((to_num(&a) as i64) | (to_num(&b) as i64)) as f64)),
            "^" => Ok(Val::Num(((to_num(&a) as i64) ^ (to_num(&b) as i64)) as f64)),
            "<<" => Ok(Val::Num(((to_num(&a) as i64) << ((to_num(&b) as i64) & 31)) as f64)),
            ">>" => Ok(Val::Num(((to_num(&a) as i64) >> ((to_num(&b) as i64) & 31)) as f64)),
            ">>>" => Ok(Val::Num(((to_num(&a) as u32) >> ((to_num(&b) as u32) & 31)) as f64)),
            "instanceof" => Ok(Val::Bool(false)),
            "in" => Ok(Val::Bool(false)),
            _ => Err(format!("неизвестная операция {}", op)),
        }
    }

    fn assign_to(&mut self, target: &Expr, env: &Env, v: Val) -> Result<(), String> {
        match target {
            Expr::Ident(name) => {
                env.assign(name, v);
                Ok(())
            }
            Expr::Member(obj, name) => {
                let o = self.eval_expr(obj, env)?;
                self.set_prop(&o, name, v);
                Ok(())
            }
            Expr::Index(obj, idx) => {
                let o = self.eval_expr(obj, env)?;
                let k = self.eval_expr(idx, env)?;
                self.set_index(&o, k, v);
                Ok(())
            }
            _ => Err("недопустимая цель присваивания".to_string()),
        }
    }

    fn call_value(&mut self, f: &Val, this: Val, args: Vec<Val>) -> Result<Val, String> {
        self.depth += 1;
        if self.depth > 120 {
            self.depth -= 1;
            return Err("слишком глубокая рекурсия".to_string());
        }
        let res = match f {
            Val::Native(nv) => self.run_native(&nv.id, nv.data.as_deref(), this, args),
            Val::Func(cl) => {
                let child = Env::new(Some(cl.env.clone()));
                if !cl.def.arrow {
                    let t = if matches!(this, Val::Undef | Val::Null) { self.window_val() } else { this };
                    child.declare("this", t);
                }
                for (i, p) in cl.def.params.iter().enumerate() {
                    if let Some(rest) = p.strip_prefix("...") {
                        let rest_args: Vec<Val> = args.iter().skip(i).cloned().collect();
                        child.declare(rest, new_arr(rest_args));
                        break;
                    }
                    let v = args.get(i).cloned().unwrap_or(Val::Undef);
                    child.declare(p, v);
                }
                child.declare("arguments", new_arr(args));
                match self.exec_stmts(&cl.def.body, &child) {
                    Ok(Flow::Return(v)) => Ok(v),
                    Ok(_) => Ok(Val::Undef),
                    Err(e) => Err(e),
                }
            }
            _ => Err(format!("значение не является функцией: {}", val_to_str(f))),
        };
        self.depth -= 1;
        res
    }
}

impl WebRt {
    fn get_prop(&mut self, obj: &Val, name: &str) -> Val {
        match obj {
            Val::Undef | Val::Null => Val::Undef,
            Val::Str(s) => match name {
                "length" => Val::Num(s.chars().count() as f64),
                _ => nmethod("str.method", name),
            },
            Val::Num(_) => match name {
                "toFixed" | "toString" | "toPrecision" => nmethod("num.method", name),
                _ => Val::Undef,
            },
            Val::Bool(_) => {
                if name == "toString" {
                    nmethod("num.method", "toString")
                } else {
                    Val::Undef
                }
            }
            Val::Arr(a) => match name {
                "length" => Val::Num(a.borrow().len() as f64),
                _ => nmethod("arr.method", name),
            },
            Val::Obj(o) => {
                if let Some(v) = o.borrow().get(name) {
                    return v;
                }
                if Rc::ptr_eq(o, &self.doc_obj) {
                    match name {
                        "title" => return sv(&self.dom.title),
                        "body" => return Val::Elem(self.dom.body),
                        "head" => {
                            if let Some(h) = self.dom.nodes.iter().position(|n| n.tag == "head") {
                                return Val::Elem(h);
                            }
                            return Val::Null;
                        }
                        "documentElement" => {
                            if let Some(h) = self.dom.nodes.iter().position(|n| n.tag == "html") {
                                return Val::Elem(h);
                            }
                            return Val::Elem(self.dom.body);
                        }
                        _ => {}
                    }
                }
                Val::Undef
            }
            Val::Elem(node) => self.get_elem_prop(*node, name),
            Val::Ctx2d(node) => match self.ctx2d.get(node) {
                Some(ctx) => match name {
                    "fillStyle" => sv(&ctx.fill),
                    "strokeStyle" => sv(&ctx.stroke),
                    "lineWidth" => Val::Num(ctx.line_width as f64),
                    "font" => sv(&ctx.font),
                    "globalAlpha" => Val::Num(ctx.global_alpha as f64),
                    "canvas" => Val::Elem(*node),
                    _ => nmethod("ctx.method", name),
                },
                None => Val::Undef,
            },
            Val::WebGl(node) => {
                if let Some(c) = gl_const(name) {
                    return Val::Num(c as f64);
                }
                match name {
                    "canvas" => Val::Elem(*node),
                    "drawingBufferWidth" => {
                        let idx = self.ensure_canvas(*node);
                        Val::Num(self.canvases[idx].w as f64)
                    }
                    "drawingBufferHeight" => {
                        let idx = self.ensure_canvas(*node);
                        Val::Num(self.canvases[idx].h as f64)
                    }
                    _ => nmethod("gl.method", name),
                }
            }
            Val::Func(_) | Val::Native(_) => {
                if name == "toString" || name == "call" || name == "apply" {
                    nmethod("fn.method", name)
                } else if name == "length" {
                    Val::Num(0.0)
                } else {
                    Val::Undef
                }
            }
            Val::Shader(_, _) | Val::Program(_, _) | Val::Loc(_) => Val::Undef,
        }
    }

    fn get_elem_prop(&mut self, node: usize, name: &str) -> Val {
        if node >= self.dom.nodes.len() {
            return Val::Undef;
        }
        match name {
            "id" => sv(self.dom.nodes[node].attr("id").unwrap_or("")),
            "value" => sv(self.dom.nodes[node].attr("value").unwrap_or("")),
            "checked" => Val::Bool(self.dom.nodes[node].attr("checked").is_some()),
            "className" => sv(self.dom.nodes[node].attr("class").unwrap_or("")),
            "tagName" => Val::Str(Rc::new(self.dom.nodes[node].tag.to_uppercase())),
            "innerHTML" => {
                let mut out = String::new();
                let kids = self.dom.nodes[node].children.clone();
                for c in kids {
                    self.dom.ser_subtree(c, &mut out);
                }
                Val::Str(Rc::new(out))
            }
            "textContent" | "innerText" => Val::Str(Rc::new(self.dom.text_content(node))),
            "width" | "height" => {
                let is_canvas = self.dom.nodes[node].tag == "canvas";
                if is_canvas {
                    let idx = self.ensure_canvas(node);
                    let v = if name == "width" { self.canvases[idx].w } else { self.canvases[idx].h };
                    Val::Num(v as f64)
                } else {
                    Val::Num(self.dom.nodes[node].attr(name).and_then(|s| s.parse::<f64>().ok()).unwrap_or(0.0))
                }
            }
            "style" => {
                if !self.styles.contains_key(&node) {
                    self.styles.insert(node, new_obj());
                }
                Val::Obj(self.styles.get(&node).cloned().unwrap())
            }
            "parentNode" => match self.dom.nodes[node].parent {
                Some(p) => Val::Elem(p),
                None => Val::Null,
            },
            "children" => {
                let kids: Vec<Val> = self.dom.nodes[node].children.iter().filter(|c| !self.dom.nodes[**c].tag.starts_with('#')).map(|c| Val::Elem(*c)).collect();
                new_arr(kids)
            }
            "onclick" | "onchange" | "oninput" => {
                let ev = &name[2..];
                self.handlers.get(&(node, ev.to_string())).and_then(|v| v.first().cloned()).unwrap_or(Val::Null)
            }
            "appendChild" | "removeChild" | "insertBefore" | "setAttribute" | "getAttribute" | "removeAttribute" | "addEventListener" | "removeEventListener" | "getContext" | "click" | "focus" | "blur" | "querySelector" | "querySelectorAll" | "append" | "remove" | "contains" => {
                nmethod("elem.method", name)
            }
            _ => Val::Undef,
        }
    }

    fn set_prop(&mut self, obj: &Val, name: &str, v: Val) {
        match obj {
            Val::Obj(o) => {
                if Rc::ptr_eq(o, &self.doc_obj) && name == "title" {
                    self.dom.title = val_to_str(&v);
                    self.dom.dirty = true;
                }
                o.borrow_mut().set(name, v);
            }
            Val::Elem(node) => self.set_elem_prop(*node, name, v),
            Val::Arr(a) => {
                if name == "length" {
                    let n = to_num(&v).max(0.0) as usize;
                    let mut arr = a.borrow_mut();
                    arr.resize(n, Val::Undef);
                }
            }
            Val::Ctx2d(node) => {
                if let Some(ctx) = self.ctx2d.get_mut(node) {
                    match name {
                        "fillStyle" => {
                            let s = val_to_str(&v);
                            if let Some(c) = parse_color(&s) {
                                ctx.fill_rgba = c;
                            }
                            ctx.fill = s;
                        }
                        "strokeStyle" => {
                            let s = val_to_str(&v);
                            if let Some(c) = parse_color(&s) {
                                ctx.stroke_rgba = c;
                            }
                            ctx.stroke = s;
                        }
                        "lineWidth" => ctx.line_width = to_num(&v).max(0.0) as f32,
                        "font" => ctx.font = val_to_str(&v),
                        "globalAlpha" => ctx.global_alpha = to_num(&v).clamp(0.0, 1.0) as f32,
                        _ => {}
                    }
                }
            }
            _ => {}
        }
    }

    fn set_elem_prop(&mut self, node: usize, name: &str, v: Val) {
        if node >= self.dom.nodes.len() {
            return;
        }
        match name {
            "innerHTML" => {
                let html = val_to_str(&v);
                self.dom.clear_children(node);
                parse_html(&html, &mut self.dom, node);
                self.sync_canvases();
                self.dom.dirty = true;
            }
            "textContent" | "innerText" => {
                let t = val_to_str(&v);
                self.dom.clear_children(node);
                if !t.is_empty() {
                    self.dom.add_text(&t, node);
                }
                self.dom.dirty = true;
            }
            "value" => {
                let s = val_to_str(&v);
                self.dom.set_attr(node, "value", &s);
                self.dom.dirty = true;
            }
            "checked" => {
                if truthy(&v) {
                    self.dom.set_attr(node, "checked", "");
                } else {
                    self.dom.remove_attr(node, "checked");
                }
                self.dom.dirty = true;
            }
            "id" => {
                let s = val_to_str(&v);
                self.dom.set_attr(node, "id", &s);
            }
            "className" => {
                let s = val_to_str(&v);
                self.dom.set_attr(node, "class", &s);
            }
            "width" | "height" => {
                let n = to_num(&v).max(1.0) as i32;
                let is_canvas = self.dom.nodes[node].tag == "canvas";
                if is_canvas {
                    let idx = self.ensure_canvas(node);
                    let (cw, ch) = (self.canvases[idx].w, self.canvases[idx].h);
                    let (nw, nh) = if name == "width" { (n, ch) } else { (cw, n) };
                    self.canvases[idx].resize(nw, nh);
                    let setv = if name == "width" { nw } else { nh };
                    self.dom.set_attr(node, name, &setv.to_string());
                } else {
                    self.dom.set_attr(node, name, &to_num(&v).to_string());
                }
                self.dom.dirty = true;
            }
            "onclick" | "onchange" | "oninput" | "onload" => {
                let ev = name[2..].to_string();
                if matches!(v, Val::Null | Val::Undef) {
                    self.handlers.remove(&(node, ev));
                } else {
                    self.handlers.insert((node, ev), vec![v]);
                }
            }
            _ => {}
        }
    }

    fn get_index(&mut self, obj: &Val, key: &Val) -> Val {
        match obj {
            Val::Arr(a) => {
                let arr = a.borrow();
                let idx = to_num(key);
                if idx >= 0.0 && (idx as usize) < arr.len() {
                    arr[idx as usize].clone()
                } else {
                    Val::Undef
                }
            }
            Val::Str(s) => {
                let idx = to_num(key);
                if idx >= 0.0 {
                    s.chars().nth(idx as usize).map(|c| Val::Str(Rc::new(c.to_string()))).unwrap_or(Val::Undef)
                } else {
                    Val::Undef
                }
            }
            Val::Obj(o) => o.borrow().get(&val_to_str(key)).unwrap_or(Val::Undef),
            Val::Elem(_) | Val::Ctx2d(_) | Val::WebGl(_) | Val::Func(_) | Val::Native(_) => self.get_prop(obj, &val_to_str(key)),
            _ => Val::Undef,
        }
    }

    fn set_index(&mut self, obj: &Val, key: Val, v: Val) {
        match obj {
            Val::Arr(a) => {
                let idx = to_num(&key);
                if idx >= 0.0 && idx < 1e7 {
                    let i = idx as usize;
                    let mut arr = a.borrow_mut();
                    if i >= arr.len() {
                        arr.resize(i + 1, Val::Undef);
                    }
                    arr[i] = v;
                }
            }
            Val::Obj(o) => o.borrow_mut().set(&val_to_str(&key), v),
            Val::Elem(node) => self.set_elem_prop(*node, &val_to_str(&key), v),
            _ => {}
        }
    }

    fn simple_sel_match(&self, node: usize, part: &str) -> bool {
        let Some(n) = self.dom.nodes.get(node) else { return false };
        if n.tag.starts_with('#') {
            return false;
        }
        let mut tag = String::new();
        let mut id: Option<String> = None;
        let mut classes: Vec<String> = Vec::new();
        let mut buf = String::new();
        let mut mode = 0u8;
        for ch in part.chars() {
            if ch == '#' || ch == '.' {
                if !buf.is_empty() {
                    match mode {
                        0 => tag = buf.clone(),
                        1 => id = Some(buf.clone()),
                        _ => classes.push(buf.clone()),
                    }
                    buf.clear();
                }
                mode = if ch == '#' { 1 } else { 2 };
            } else {
                buf.push(ch);
            }
        }
        if !buf.is_empty() {
            match mode {
                0 => tag = buf,
                1 => id = Some(buf),
                _ => classes.push(buf),
            }
        }
        if !tag.is_empty() && tag != "*" && !n.tag.eq_ignore_ascii_case(&tag) {
            return false;
        }
        if let Some(i) = &id {
            if n.attr("id") != Some(i.as_str()) {
                return false;
            }
        }
        if !classes.is_empty() {
            let cl = n.attr("class").unwrap_or("");
            for c in &classes {
                if !cl.split_whitespace().any(|x| x == c) {
                    return false;
                }
            }
        }
        true
    }

    fn selector_match(&self, node: usize, sel: &str) -> bool {
        for alt in sel.split(',') {
            let alt = alt.trim();
            if alt.is_empty() {
                continue;
            }
            let parts: Vec<&str> = alt.split_whitespace().collect();
            if parts.is_empty() {
                continue;
            }
            let last = parts[parts.len() - 1];
            // псевдоклассы и атрибуты отбрасываем
            let last = last.split(':').next().unwrap_or(last);
            if !self.simple_sel_match(node, last) {
                continue;
            }
            if parts.len() == 1 {
                return true;
            }
            let mut pi = parts.len() - 1;
            let mut cur = self.dom.nodes.get(node).and_then(|n| n.parent);
            while let Some(p) = cur {
                if pi == 0 {
                    break;
                }
                let part = parts[pi - 1].split(':').next().unwrap_or(parts[pi - 1]);
                if self.simple_sel_match(p, part) {
                    pi -= 1;
                    if pi == 0 {
                        return true;
                    }
                }
                cur = self.dom.nodes.get(p).and_then(|n| n.parent);
            }
        }
        false
    }

    fn q_first(&self, idx: usize, sel: &str) -> Option<usize> {
        let n = self.dom.nodes.get(idx)?;
        for c in &n.children {
            if self.selector_match(*c, sel) {
                return Some(*c);
            }
            if let Some(f) = self.q_first(*c, sel) {
                return Some(f);
            }
        }
        None
    }

    fn q_all(&self, idx: usize, sel: &str, out: &mut Vec<Val>) {
        if out.len() >= 500 {
            return;
        }
        let Some(n) = self.dom.nodes.get(idx) else { return };
        for c in &n.children {
            if self.selector_match(*c, sel) {
                out.push(Val::Elem(*c));
            }
            self.q_all(*c, sel, out);
        }
    }

    fn dom_append(&mut self, parent: usize, child: usize) {
        if parent >= self.dom.nodes.len() || child >= self.dom.nodes.len() || parent == child {
            return;
        }
        // не допускаем цикла
        let mut p = Some(parent);
        while let Some(x) = p {
            if x == child {
                return;
            }
            p = self.dom.nodes.get(x).and_then(|n| n.parent);
        }
        self.dom.detach(child);
        self.dom.nodes[child].parent = Some(parent);
        self.dom.nodes[parent].children.push(child);
        self.sync_canvases();
        self.dom.dirty = true;
    }
}

fn gl_const(name: &str) -> Option<u32> {
    Some(match name {
        "ARRAY_BUFFER" => 0x8892,
        "ELEMENT_ARRAY_BUFFER" => 0x8893,
        "VERTEX_SHADER" => 0x8B31,
        "FRAGMENT_SHADER" => 0x8B30,
        "COMPILE_STATUS" => 0x8B81,
        "LINK_STATUS" => 0x8B82,
        "COLOR_BUFFER_BIT" => 0x4000,
        "DEPTH_BUFFER_BIT" => 0x0100,
        "TRIANGLES" => 4,
        "TRIANGLE_STRIP" => 5,
        "TRIANGLE_FAN" => 6,
        "POINTS" => 0,
        "LINES" => 1,
        "LINE_LOOP" => 2,
        "LINE_STRIP" => 3,
        "FLOAT" => 0x1406,
        "UNSIGNED_SHORT" => 0x1403,
        "UNSIGNED_BYTE" => 0x1401,
        "DEPTH_TEST" => 0x0B71,
        "CULL_FACE" => 0x0B44,
        "BLEND" => 0x0BE2,
        "LEQUAL" => 0x0203,
        "LESS" => 0x0201,
        "STATIC_DRAW" => 0x88E4,
        "DYNAMIC_DRAW" => 0x88E8,
        "STREAM_DRAW" => 0x88E0,
        "RGB" => 0x1907,
        "RGBA" => 0x1908,
        _ => return None,
    })
}

fn json_quote(s: &str) -> String {
    let mut o = String::from("\"");
    for c in s.chars() {
        match c {
            '"' => o.push_str("\\\""),
            '\\' => o.push_str("\\\\"),
            '\n' => o.push_str("\\n"),
            '\r' => o.push_str("\\r"),
            '\t' => o.push_str("\\t"),
            c if (c as u32) < 32 => o.push_str(&format!("\\u{:04x}", c as u32)),
            c => o.push(c),
        }
    }
    o.push('"');
    o
}

fn json_stringify(v: &Val, depth: usize) -> Option<String> {
    if depth > 20 {
        return None;
    }
    Some(match v {
        Val::Undef | Val::Func(_) | Val::Native(_) => return None,
        Val::Null => "null".to_string(),
        Val::Bool(b) => b.to_string(),
        Val::Num(x) => {
            if x.is_finite() {
                num_str(*x)
            } else {
                "null".to_string()
            }
        }
        Val::Str(s) => json_quote(s),
        Val::Arr(a) => {
            let mut parts = Vec::new();
            for it in a.borrow().iter() {
                parts.push(json_stringify(it, depth + 1).unwrap_or_else(|| "null".to_string()));
            }
            format!("[{}]", parts.join(","))
        }
        Val::Obj(o) => {
            let mut parts = Vec::new();
            for (k, pv) in o.borrow().props.iter() {
                if let Some(s) = json_stringify(pv, depth + 1) {
                    parts.push(format!("{}:{}", json_quote(k), s));
                }
            }
            format!("{{{}}}", parts.join(","))
        }
        _ => return None,
    })
}

fn jp_skip(b: &[char], i: &mut usize) {
    while *i < b.len() && b[*i].is_whitespace() {
        *i += 1;
    }
}

fn jp_string(b: &[char], i: &mut usize) -> Result<String, String> {
    if *i >= b.len() || b[*i] != '"' {
        return Err("JSON: ожидалась строка".to_string());
    }
    *i += 1;
    let mut s = String::new();
    while *i < b.len() && b[*i] != '"' {
        let c = b[*i];
        if c == '\\' && *i + 1 < b.len() {
            *i += 1;
            match b[*i] {
                'n' => s.push('\n'),
                't' => s.push('\t'),
                'r' => s.push('\r'),
                '"' => s.push('"'),
                '\\' => s.push('\\'),
                '/' => s.push('/'),
                'u' if *i + 4 < b.len() => {
                    let hex: String = b[*i + 1..*i + 5].iter().collect();
                    if let Ok(v) = u32::from_str_radix(&hex, 16) {
                        if let Some(ch) = char::from_u32(v) {
                            s.push(ch);
                        }
                    }
                    *i += 4;
                }
                other => s.push(other),
            }
            *i += 1;
        } else {
            s.push(c);
            *i += 1;
        }
    }
    if *i < b.len() {
        *i += 1;
    }
    Ok(s)
}

fn jp_value(b: &[char], i: &mut usize, depth: usize) -> Result<Val, String> {
    if depth > 60 {
        return Err("JSON: слишком глубокая вложенность".to_string());
    }
    jp_skip(b, i);
    if *i >= b.len() {
        return Err("JSON: неожиданный конец".to_string());
    }
    match b[*i] {
        '{' => {
            *i += 1;
            let o = new_obj();
            jp_skip(b, i);
            if *i < b.len() && b[*i] == '}' {
                *i += 1;
                return Ok(Val::Obj(o));
            }
            loop {
                jp_skip(b, i);
                let k = jp_string(b, i)?;
                jp_skip(b, i);
                if *i >= b.len() || b[*i] != ':' {
                    return Err("JSON: ожидалось «:»".to_string());
                }
                *i += 1;
                let v = jp_value(b, i, depth + 1)?;
                o.borrow_mut().set(&k, v);
                jp_skip(b, i);
                if *i < b.len() && b[*i] == ',' {
                    *i += 1;
                    continue;
                }
                if *i < b.len() && b[*i] == '}' {
                    *i += 1;
                    break;
                }
                return Err("JSON: ожидалась «,» или «}»".to_string());
            }
            Ok(Val::Obj(o))
        }
        '[' => {
            *i += 1;
            let mut items = Vec::new();
            jp_skip(b, i);
            if *i < b.len() && b[*i] == ']' {
                *i += 1;
                return Ok(new_arr(items));
            }
            loop {
                items.push(jp_value(b, i, depth + 1)?);
                jp_skip(b, i);
                if *i < b.len() && b[*i] == ',' {
                    *i += 1;
                    continue;
                }
                if *i < b.len() && b[*i] == ']' {
                    *i += 1;
                    break;
                }
                return Err("JSON: ожидалась «,» или «]»".to_string());
            }
            Ok(new_arr(items))
        }
        '"' => Ok(Val::Str(Rc::new(jp_string(b, i)?))),
        't' => {
            if b[*i..].starts_with(&['t', 'r', 'u', 'e']) {
                *i += 4;
                Ok(Val::Bool(true))
            } else {
                Err("JSON: некорректный литерал".to_string())
            }
        }
        'f' => {
            if b[*i..].starts_with(&['f', 'a', 'l', 's', 'e']) {
                *i += 5;
                Ok(Val::Bool(false))
            } else {
                Err("JSON: некорректный литерал".to_string())
            }
        }
        'n' => {
            if b[*i..].starts_with(&['n', 'u', 'l', 'l']) {
                *i += 4;
                Ok(Val::Null)
            } else {
                Err("JSON: некорректный литерал".to_string())
            }
        }
        _ => {
            let s = *i;
            while *i < b.len() && (b[*i].is_ascii_digit() || matches!(b[*i], '-' | '+' | '.' | 'e' | 'E')) {
                *i += 1;
            }
            let raw: String = b[s..*i].iter().collect();
            raw.parse::<f64>().map(Val::Num).map_err(|_| "JSON: некорректное число".to_string())
        }
    }
}

fn json_parse(s: &str) -> Result<Val, String> {
    let b: Vec<char> = s.chars().collect();
    let mut i = 0usize;
    let v = jp_value(&b, &mut i, 0)?;
    Ok(v)
}

fn rnd_f64() -> f64 {
    use std::sync::atomic::{AtomicU64, Ordering};
    static SEED: AtomicU64 = AtomicU64::new(0x9E3779B97F4A7C15);
    let mut x = SEED.fetch_add(0x9E3779B97F4A7C15, Ordering::Relaxed);
    x ^= x >> 30;
    x = x.wrapping_mul(0xBF58476D1CE4E5B9);
    x ^= x >> 27;
    x = x.wrapping_mul(0x94D049BB133111EB);
    x ^= x >> 31;
    (x >> 11) as f64 / (1u64 << 53) as f64
}

fn arr_f32(v: &Val) -> Vec<f32> {
    match v {
        Val::Arr(a) => a.borrow().iter().map(|x| to_num(x) as f32).collect(),
        Val::Num(x) => vec![*x as f32],
        _ => Vec::new(),
    }
}

fn json_to_val(s: &str) -> Val {
    match json_parse(s) {
        Ok(v) => v,
        Err(_) => Val::Undef,
    }
}

impl WebRt {
    fn arg_num(&self, args: &[Val], i: usize) -> f64 {
        args.get(i).map(to_num).unwrap_or(0.0)
    }
    fn arg_str(&self, args: &[Val], i: usize) -> String {
        args.get(i).map(val_to_str).unwrap_or_default()
    }

    fn get_context(&mut self, node: usize, kind: &str) -> Val {
        let ci = self.ensure_canvas(node);
        match kind {
            "2d" => {
                self.ctx2d.entry(node).or_insert_with(Ctx2D::new);
                Val::Ctx2d(node)
            }
            "webgl" | "experimental-webgl" | "webgl2" => {
                if self.canvases[ci].gl.is_none() {
                    let (w, h) = (self.canvases[ci].w, self.canvases[ci].h);
                    self.canvases[ci].gl = Some(WebGl::new(w, h));
                }
                Val::WebGl(node)
            }
            _ => Val::Null,
        }
    }

    fn create_node_detached(&mut self, tag: &str) -> usize {
        let idx = self.dom.nodes.len();
        let mut attrs = Vec::new();
        if tag == "canvas" {
            attrs.push(("id".to_string(), format!("cv{}", idx)));
        }
        self.dom.nodes.push(Node { tag: tag.to_string(), attrs, children: Vec::new(), text: String::new(), parent: None });
        idx
    }

    fn with_ctx2d(&mut self, node: usize, f: impl FnOnce(&mut Ctx2D, &mut CanvasState)) -> bool {
        let ci = self.ensure_canvas(node);
        let Some(ctx) = self.ctx2d.get_mut(&node) else { return false };
        let Some(st) = self.canvases.get_mut(ci) else { return false };
        f(ctx, st);
        true
    }

    fn gl_call(&mut self, node: usize, name: &str, args: &[Val]) -> Result<Val, String> {
        let ci = self.ensure_canvas(node);
        let Some(gl) = self.canvases[ci].gl.as_mut() else { return Ok(Val::Undef) };
        let num = |i: usize| -> f64 { args.get(i).map(to_num).unwrap_or(0.0) };
        match name {
            "clearColor" => gl.clear_color(num(0) as f32, num(1) as f32, num(2) as f32, num(3) as f32),
            "clear" => gl.clear(num(0) as u32),
            "clearDepth" => gl.set_clear_depth(num(0) as f32),
            "viewport" => gl.viewport(num(0) as i32, num(1) as i32, num(2) as i32, num(3) as i32),
            "enable" => match num(0) as u32 {
                0x0B71 => gl.set_depth_test(true),
                0x0B44 => gl.set_cull(true),
                _ => {}
            },
            "disable" => match num(0) as u32 {
                0x0B71 => gl.set_depth_test(false),
                0x0B44 => gl.set_cull(false),
                _ => {}
            },
            "createShader" => {
                let id = gl.create_shader(num(0) as u32);
                return Ok(Val::Shader(node, id));
            }
            "shaderSource" => {
                if let (Some(Val::Shader(_, id)), Some(src)) = (args.get(0), args.get(1)) {
                    gl.shader_source(*id, &val_to_str(src));
                }
            }
            "compileShader" => {
                if let Some(Val::Shader(_, id)) = args.get(0) {
                    gl.compile_shader(*id);
                }
            }
            "getShaderParameter" | "getProgramParameter" => return Ok(Val::Bool(true)),
            "getShaderInfoLog" | "getProgramInfoLog" => return Ok(sv("")),
            "createProgram" => {
                let id = gl.create_program();
                return Ok(Val::Program(node, id));
            }
            "attachShader" => {
                if let (Some(Val::Program(_, p)), Some(Val::Shader(_, s))) = (args.get(0), args.get(1)) {
                    gl.attach_shader(*p, *s);
                }
            }
            "linkProgram" => {
                if let Some(Val::Program(_, p)) = args.get(0) {
                    gl.link_program(*p);
                }
            }
            "useProgram" => {
                if let Some(Val::Program(_, p)) = args.get(0) {
                    gl.use_program(*p);
                }
            }
            "getAttribLocation" => {
                if let (Some(Val::Program(_, p)), Some(n)) = (args.get(0), args.get(1)) {
                    let loc = gl.get_attrib_location(*p, &val_to_str(n));
                    return Ok(Val::Num(loc as f64));
                }
            }
            "getUniformLocation" => {
                let _ = args.get(0);
                if let Some(n) = args.get(1) {
                    // location хранит имя uniform: шейдер ищет значение по имени переменной
                    return Ok(Val::Loc(Rc::new(val_to_str(n))));
                }
            }
            "createBuffer" => {
                let id = gl.create_buffer();
                return Ok(Val::Num(id as f64));
            }
            "bindBuffer" => {
                let t = num(0) as u32;
                let b = match args.get(1) {
                    Some(Val::Null) | Some(Val::Undef) | None => None,
                    _ => Some(num(1) as u32),
                };
                gl.bind_buffer(t, b);
            }
            "bufferData" => {
                let t = num(0) as u32;
                if let Some(data) = args.get(1) {
                    match data {
                        Val::Arr(a) => {
                            let v: Vec<f32> = a.borrow().iter().map(|x| to_num(x) as f32).collect();
                            gl.buffer_data_f32(t, &v);
                        }
                        _ => {
                            let n = (num(1).max(0.0) as usize).min(1_000_000);
                            gl.buffer_data_f32(t, &vec![0.0; n]);
                        }
                    }
                }
            }
            "enableVertexAttribArray" => gl.set_attrib_enabled(num(0) as i32, true),
            "disableVertexAttribArray" => gl.set_attrib_enabled(num(0) as i32, false),
            "vertexAttribPointer" => gl.vertex_attrib_pointer(num(0) as i32, num(1) as i32, num(4) as i32, num(5) as i32),
            "drawArrays" => gl.draw_arrays(num(0) as u32, num(1) as i32, num(2) as i32),
            "drawElements" => gl.draw_elements(num(0) as u32, num(1) as i32, num(3) as i32),
            "uniformMatrix4fv" => {
                if let (Some(Val::Loc(l)), Some(v)) = (args.get(0), args.get(2)) {
                    let vals = arr_f32(v);
                    gl.set_uniform(l, &vals);
                }
            }
            "uniform4fv" | "uniform3fv" | "uniform2fv" | "uniform1fv" => {
                if let (Some(Val::Loc(l)), Some(v)) = (args.get(0), args.get(1)) {
                    let vals = arr_f32(v);
                    gl.set_uniform(l, &vals);
                }
            }
            "uniform4f" => {
                if let Some(Val::Loc(l)) = args.get(0) {
                    gl.set_uniform(l, &[num(1) as f32, num(2) as f32, num(3) as f32, num(4) as f32]);
                }
            }
            "uniform3f" => {
                if let Some(Val::Loc(l)) = args.get(0) {
                    gl.set_uniform(l, &[num(1) as f32, num(2) as f32, num(3) as f32]);
                }
            }
            "uniform2f" => {
                if let Some(Val::Loc(l)) = args.get(0) {
                    gl.set_uniform(l, &[num(1) as f32, num(2) as f32]);
                }
            }
            "uniform1f" | "uniform1i" => {
                if let Some(Val::Loc(l)) = args.get(0) {
                    gl.set_uniform(l, &[num(1) as f32]);
                }
            }
            "getExtension" => return Ok(Val::Null),
            "getError" => return Ok(Val::Num(0.0)),
            "getParameter" => return Ok(Val::Num(0.0)),
            _ => {}
        }
        Ok(Val::Undef)
    }
}

impl WebRt {
    fn math_fn(&mut self, name: &str, args: &[Val]) -> Result<Val, String> {
        let a0 = args.get(0).map(to_num).unwrap_or(f64::NAN);
        let v = match name {
            "floor" => a0.floor(),
            "ceil" => a0.ceil(),
            "round" => a0.round(),
            "trunc" => a0.trunc(),
            "abs" => a0.abs(),
            "sqrt" => a0.sqrt(),
            "sin" => a0.sin(),
            "cos" => a0.cos(),
            "tan" => a0.tan(),
            "asin" => a0.asin(),
            "acos" => a0.acos(),
            "atan" => a0.atan(),
            "log" => a0.ln(),
            "log2" => a0.log2(),
            "log10" => a0.log10(),
            "exp" => a0.exp(),
            "sign" => if a0 > 0.0 { 1.0 } else if a0 < 0.0 { -1.0 } else { a0 },
            "atan2" => a0.atan2(args.get(1).map(to_num).unwrap_or(0.0)),
            "pow" => a0.powf(args.get(1).map(to_num).unwrap_or(1.0)),
            "min" => args.iter().map(to_num).fold(f64::INFINITY, f64::min),
            "max" => args.iter().map(to_num).fold(f64::NEG_INFINITY, f64::max),
            "random" => rnd_f64(),
            _ => f64::NAN,
        };
        Ok(Val::Num(v))
    }

    fn str_method(&mut self, name: &str, this: Val, args: Vec<Val>) -> Result<Val, String> {
        let s = match &this {
            Val::Str(v) => (**v).clone(),
            other => val_to_str(other),
        };
        match name {
            "toUpperCase" => Ok(sv(&s.to_uppercase())),
            "toLowerCase" => Ok(sv(&s.to_lowercase())),
            "trim" => Ok(sv(s.trim())),
            "trimStart" => Ok(sv(s.trim_start())),
            "trimEnd" => Ok(sv(s.trim_end())),
            "charAt" => {
                let i = self.arg_num(&args, 0).max(0.0) as usize;
                Ok(s.chars().nth(i).map(|c| Val::Str(Rc::new(c.to_string()))).unwrap_or_else(|| sv("")))
            }
            "at" => {
                let n = s.chars().count() as i64;
                let mut i = self.arg_num(&args, 0) as i64;
                if i < 0 {
                    i += n;
                }
                Ok(if i >= 0 { s.chars().nth(i as usize).map(|c| Val::Str(Rc::new(c.to_string()))).unwrap_or_else(|| sv("")) } else { sv("") })
            }
            "charCodeAt" => {
                let i = self.arg_num(&args, 0).max(0.0) as usize;
                Ok(Val::Num(s.chars().nth(i).map(|c| c as u32 as f64).unwrap_or(f64::NAN)))
            }
            "indexOf" => {
                let sub = self.arg_str(&args, 0);
                Ok(Val::Num(match s.find(&sub) {
                    Some(b) => s[..b].chars().count() as f64,
                    None => -1.0,
                }))
            }
            "lastIndexOf" => {
                let sub = self.arg_str(&args, 0);
                Ok(Val::Num(match s.rfind(&sub) {
                    Some(b) => s[..b].chars().count() as f64,
                    None => -1.0,
                }))
            }
            "includes" => Ok(Val::Bool(s.contains(&self.arg_str(&args, 0)))),
            "startsWith" => Ok(Val::Bool(s.starts_with(&self.arg_str(&args, 0)))),
            "endsWith" => Ok(Val::Bool(s.ends_with(&self.arg_str(&args, 0)))),
            "slice" => {
                let n = s.chars().count() as i64;
                let mut a = self.arg_num(&args, 0) as i64;
                let mut b = if args.len() > 1 && !matches!(args[1], Val::Undef) { self.arg_num(&args, 1) as i64 } else { n };
                if a < 0 {
                    a = (n + a).max(0);
                }
                if b < 0 {
                    b = (n + b).max(0);
                }
                let a = a.clamp(0, n) as usize;
                let b = b.clamp(0, n) as usize;
                let out: String = if b > a { s.chars().skip(a).take(b - a).collect() } else { String::new() };
                Ok(sv(&out))
            }
            "substring" => {
                let n = s.chars().count() as usize;
                let a = (self.arg_num(&args, 0).max(0.0) as usize).min(n);
                let b = if args.len() > 1 && !matches!(args[1], Val::Undef) { (self.arg_num(&args, 1).max(0.0) as usize).min(n) } else { n };
                let (lo, hi) = if a <= b { (a, b) } else { (b, a) };
                Ok(sv(&s.chars().skip(lo).take(hi - lo).collect::<String>()))
            }
            "substr" => {
                let n = s.chars().count() as i64;
                let mut a = self.arg_num(&args, 0) as i64;
                if a < 0 {
                    a = (n + a).max(0);
                }
                let len = if args.len() > 1 { self.arg_num(&args, 1).max(0.0) as i64 } else { n - a };
                let out: String = s.chars().skip(a.max(0) as usize).take(len.max(0) as usize).collect();
                Ok(sv(&out))
            }
            "split" => {
                let sep = self.arg_str(&args, 0);
                let parts: Vec<Val> = if sep.is_empty() {
                    s.chars().map(|c| Val::Str(Rc::new(c.to_string()))).collect()
                } else {
                    s.split(&sep).map(sv).collect()
                };
                Ok(new_arr(parts))
            }
            "replace" | "replaceAll" => {
                let a = self.arg_str(&args, 0);
                let b = self.arg_str(&args, 1);
                let out = if name == "replaceAll" { s.replace(&a, &b) } else { s.replacen(&a, &b, 1) };
                Ok(sv(&out))
            }
            "repeat" => {
                let n = self.arg_num(&args, 0).clamp(0.0, 10000.0) as usize;
                Ok(sv(&s.repeat(n)))
            }
            "padStart" | "padEnd" => {
                let n = self.arg_num(&args, 0).max(0.0) as usize;
                let pad = if args.len() > 1 { self.arg_str(&args, 1) } else { " ".to_string() };
                let pad = if pad.is_empty() { " ".to_string() } else { pad };
                let cur = s.chars().count();
                if cur >= n {
                    return Ok(sv(&s));
                }
                let fill: String = pad.chars().cycle().take(n - cur).collect();
                if name == "padStart" {
                    Ok(sv(&format!("{}{}", fill, s)))
                } else {
                    Ok(sv(&format!("{}{}", s, fill)))
                }
            }
            "concat" => {
                let mut out = s;
                for a in &args {
                    out.push_str(&val_to_str(a));
                }
                Ok(sv(&out))
            }
            "toString" => Ok(sv(&s)),
            _ => Ok(Val::Undef),
        }
    }

    fn arr_method(&mut self, name: &str, this: Val, args: Vec<Val>) -> Result<Val, String> {
        let arr = match &this {
            Val::Arr(a) => a.clone(),
            _ => return Ok(Val::Undef),
        };
        match name {
            "push" => {
                let mut a = arr.borrow_mut();
                for v in args {
                    a.push(v);
                }
                Ok(Val::Num(a.len() as f64))
            }
            "pop" => Ok(arr.borrow_mut().pop().unwrap_or(Val::Undef)),
            "shift" => {
                let mut a = arr.borrow_mut();
                if a.is_empty() {
                    Ok(Val::Undef)
                } else {
                    Ok(a.remove(0))
                }
            }
            "unshift" => {
                let mut a = arr.borrow_mut();
                for v in args.into_iter().rev() {
                    a.insert(0, v);
                }
                Ok(Val::Num(a.len() as f64))
            }
            "slice" => {
                let len = arr.borrow().len() as i64;
                let mut a = self.arg_num(&args, 0) as i64;
                let mut b = if args.len() > 1 && !matches!(args[1], Val::Undef) { self.arg_num(&args, 1) as i64 } else { len };
                if a < 0 {
                    a = (len + a).max(0);
                }
                if b < 0 {
                    b = (len + b).max(0);
                }
                let a = a.clamp(0, len) as usize;
                let b = b.clamp(0, len) as usize;
                let out: Vec<Val> = if b > a { arr.borrow()[a..b].to_vec() } else { Vec::new() };
                Ok(new_arr(out))
            }
            "splice" => {
                let len = arr.borrow().len() as i64;
                let mut start = self.arg_num(&args, 0) as i64;
                if start < 0 {
                    start = (len + start).max(0);
                }
                let start = start.clamp(0, len) as usize;
                let del = if args.len() > 1 { (self.arg_num(&args, 1).max(0.0) as usize).min(len as usize - start) } else { (len as usize).saturating_sub(start) };
                let insert: Vec<Val> = args.iter().skip(2).cloned().collect();
                let removed: Vec<Val> = {
                    let mut a = arr.borrow_mut();
                    let removed: Vec<Val> = a.splice(start..start + del, insert).collect();
                    removed
                };
                Ok(new_arr(removed))
            }
            "join" => {
                let sep = if args.is_empty() || matches!(args[0], Val::Undef) { ",".to_string() } else { val_to_str(&args[0]) };
                let parts: Vec<String> = arr.borrow().iter().map(|x| if matches!(x, Val::Undef | Val::Null) { String::new() } else { val_to_str(x) }).collect();
                Ok(sv(&parts.join(&sep)))
            }
            "indexOf" => {
                let v = args.get(0).cloned().unwrap_or(Val::Undef);
                for (i, x) in arr.borrow().iter().enumerate() {
                    if strict_eq(x, &v) {
                        return Ok(Val::Num(i as f64));
                    }
                }
                Ok(Val::Num(-1.0))
            }
            "includes" => {
                let v = args.get(0).cloned().unwrap_or(Val::Undef);
                Ok(Val::Bool(arr.borrow().iter().any(|x| strict_eq(x, &v))))
            }
            "forEach" => {
                let f = args.get(0).cloned().unwrap_or(Val::Undef);
                let items = arr.borrow().clone();
                for (i, x) in items.into_iter().enumerate() {
                    self.call_value(&f, Val::Undef, vec![x, Val::Num(i as f64), this.clone()])?;
                }
                Ok(Val::Undef)
            }
            "map" => {
                let f = args.get(0).cloned().unwrap_or(Val::Undef);
                let items = arr.borrow().clone();
                let mut out = Vec::with_capacity(items.len());
                for (i, x) in items.into_iter().enumerate() {
                    out.push(self.call_value(&f, Val::Undef, vec![x, Val::Num(i as f64), this.clone()])?);
                }
                Ok(new_arr(out))
            }
            "filter" => {
                let f = args.get(0).cloned().unwrap_or(Val::Undef);
                let items = arr.borrow().clone();
                let mut out = Vec::new();
                for (i, x) in items.into_iter().enumerate() {
                    let r = self.call_value(&f, Val::Undef, vec![x.clone(), Val::Num(i as f64), this.clone()])?;
                    if truthy(&r) {
                        out.push(x);
                    }
                }
                Ok(new_arr(out))
            }
            "find" => {
                let f = args.get(0).cloned().unwrap_or(Val::Undef);
                let items = arr.borrow().clone();
                for (i, x) in items.into_iter().enumerate() {
                    let r = self.call_value(&f, Val::Undef, vec![x.clone(), Val::Num(i as f64), this.clone()])?;
                    if truthy(&r) {
                        return Ok(x);
                    }
                }
                Ok(Val::Undef)
            }
            "findIndex" => {
                let f = args.get(0).cloned().unwrap_or(Val::Undef);
                let items = arr.borrow().clone();
                for (i, x) in items.into_iter().enumerate() {
                    let r = self.call_value(&f, Val::Undef, vec![x, Val::Num(i as f64), this.clone()])?;
                    if truthy(&r) {
                        return Ok(Val::Num(i as f64));
                    }
                }
                Ok(Val::Num(-1.0))
            }
            "some" | "every" => {
                let f = args.get(0).cloned().unwrap_or(Val::Undef);
                let items = arr.borrow().clone();
                let every = name == "every";
                let mut res = every;
                for (i, x) in items.into_iter().enumerate() {
                    let r = truthy(&self.call_value(&f, Val::Undef, vec![x, Val::Num(i as f64), this.clone()])?);
                    if every && !r {
                        res = false;
                        break;
                    }
                    if !every && r {
                        res = true;
                        break;
                    }
                }
                Ok(Val::Bool(res))
            }
            "reduce" => {
                let f = args.get(0).cloned().unwrap_or(Val::Undef);
                let items = arr.borrow().clone();
                let mut idx = 0usize;
                let mut acc = if args.len() > 1 {
                    args[1].clone()
                } else if !items.is_empty() {
                    idx = 1;
                    items[0].clone()
                } else {
                    return Ok(Val::Undef);
                };
                for i in idx..items.len() {
                    acc = self.call_value(&f, Val::Undef, vec![acc, items[i].clone(), Val::Num(i as f64), this.clone()])?;
                }
                let _ = &mut idx;
                Ok(acc)
            }
            "sort" => {
                let mut items = arr.borrow().clone();
                let cmp = args.get(0).cloned().filter(|v| !matches!(v, Val::Undef | Val::Null));
                if let Some(f) = cmp {
                    for i in 1..items.len() {
                        let mut j = i;
                        while j > 0 {
                            let c = self.call_value(&f, Val::Undef, vec![items[j - 1].clone(), items[j].clone()])?;
                            if to_num(&c) > 0.0 {
                                items.swap(j - 1, j);
                                j -= 1;
                            } else {
                                break;
                            }
                        }
                    }
                } else {
                    items.sort_by(|a, b| {
                        if matches!(a, Val::Str(_)) && matches!(b, Val::Str(_)) {
                            val_to_str(a).cmp(&val_to_str(b))
                        } else {
                            to_num(a).partial_cmp(&to_num(b)).unwrap_or(std::cmp::Ordering::Equal)
                        }
                    });
                }
                *arr.borrow_mut() = items;
                Ok(Val::Arr(arr.clone()))
            }
            "reverse" => {
                arr.borrow_mut().reverse();
                Ok(Val::Arr(arr.clone()))
            }
            "fill" => {
                let v = args.get(0).cloned().unwrap_or(Val::Undef);
                let mut a = arr.borrow_mut();
                for x in a.iter_mut() {
                    *x = v.clone();
                }
                Ok(Val::Arr(arr.clone()))
            }
            "concat" => {
                let mut out = arr.borrow().clone();
                for a in &args {
                    match a {
                        Val::Arr(other) => out.extend(other.borrow().iter().cloned()),
                        other => out.push(other.clone()),
                    }
                }
                Ok(new_arr(out))
            }
            "at" => {
                let len = arr.borrow().len() as i64;
                let mut i = self.arg_num(&args, 0) as i64;
                if i < 0 {
                    i += len;
                }
                if i >= 0 && i < len {
                    Ok(arr.borrow()[i as usize].clone())
                } else {
                    Ok(Val::Undef)
                }
            }
            _ => Ok(Val::Undef),
        }
    }

    fn elem_method(&mut self, name: &str, this: Val, args: &[Val]) -> Result<Val, String> {
        let node = match this {
            Val::Elem(n) => n,
            _ => return Ok(Val::Undef),
        };
        match name {
            "appendChild" => {
                if let Some(Val::Elem(c)) = args.get(0) {
                    self.dom_append(node, *c);
                    return Ok(Val::Elem(*c));
                }
                Ok(args.get(0).cloned().unwrap_or(Val::Undef))
            }
            "append" => {
                for a in args {
                    match a {
                        Val::Elem(c) => self.dom_append(node, *c),
                        other => {
                            let t = val_to_str(other);
                            self.dom.add_text(&t, node);
                            self.dom.dirty = true;
                        }
                    }
                }
                Ok(Val::Undef)
            }
            "removeChild" => {
                if let Some(Val::Elem(c)) = args.get(0) {
                    self.dom.detach(*c);
                    self.dom.dirty = true;
                    return Ok(Val::Elem(*c));
                }
                Ok(Val::Undef)
            }
            "insertBefore" => {
                if let (Some(Val::Elem(nc)), Some(Val::Elem(rc))) = (args.get(0), args.get(1)) {
                    if let Some(p) = self.dom.nodes.get(*rc).and_then(|x| x.parent) {
                        self.dom.detach(*nc);
                        if let Some(pi) = self.dom.nodes[p].children.iter().position(|x| x == rc) {
                            self.dom.nodes[p].children.insert(pi, *nc);
                        } else {
                            self.dom.nodes[p].children.push(*nc);
                        }
                        self.dom.nodes[*nc].parent = Some(p);
                        self.sync_canvases();
                        self.dom.dirty = true;
                        return Ok(Val::Elem(*nc));
                    }
                }
                Ok(Val::Undef)
            }
            "setAttribute" => {
                let k = self.arg_str(args, 0).to_lowercase();
                let v = self.arg_str(args, 1);
                self.dom.set_attr(node, &k, &v);
                self.sync_canvases();
                self.dom.dirty = true;
                Ok(Val::Undef)
            }
            "getAttribute" => {
                let k = self.arg_str(args, 0);
                Ok(self.dom.nodes.get(node).and_then(|n| n.attr(&k)).map(sv).unwrap_or(Val::Null))
            }
            "removeAttribute" => {
                let k = self.arg_str(args, 0);
                self.dom.remove_attr(node, &k);
                self.dom.dirty = true;
                Ok(Val::Undef)
            }
            "addEventListener" => {
                let ev = self.arg_str(args, 0).to_lowercase();
                if let Some(f) = args.get(1).cloned() {
                    if ev == "domcontentloaded" || ev == "load" {
                        self.on_load.push(f);
                    } else {
                        self.handlers.entry((node, ev)).or_default().push(f);
                    }
                }
                Ok(Val::Undef)
            }
            "removeEventListener" => {
                let ev = self.arg_str(args, 0).to_lowercase();
                self.handlers.remove(&(node, ev));
                Ok(Val::Undef)
            }
            "getContext" => {
                let kind = self.arg_str(args, 0);
                Ok(self.get_context(node, &kind))
            }
            "click" => {
                self.click_node(node);
                Ok(Val::Undef)
            }
            "focus" | "blur" => Ok(Val::Undef),
            "querySelector" => {
                let sel = self.arg_str(args, 0);
                Ok(match self.q_first(node, &sel) {
                    Some(n) => Val::Elem(n),
                    None => Val::Null,
                })
            }
            "querySelectorAll" => {
                let sel = self.arg_str(args, 0);
                let mut out = Vec::new();
                self.q_all(node, &sel, &mut out);
                Ok(new_arr(out))
            }
            "remove" => {
                self.dom.detach(node);
                self.dom.dirty = true;
                Ok(Val::Undef)
            }
            "contains" => {
                if let Some(Val::Elem(c)) = args.get(0) {
                    let mut p = Some(*c);
                    while let Some(x) = p {
                        if x == node {
                            return Ok(Val::Bool(true));
                        }
                        p = self.dom.nodes.get(x).and_then(|n| n.parent);
                    }
                }
                Ok(Val::Bool(false))
            }
            _ => Ok(Val::Undef),
        }
    }

    fn ctx_method(&mut self, name: &str, this: Val, args: &[Val]) -> Result<Val, String> {
        let node = match this {
            Val::Ctx2d(n) => n,
            _ => return Ok(Val::Undef),
        };
        let a = |i: usize| -> f32 { args.get(i).map(to_num).unwrap_or(0.0) as f32 };
        match name {
            "fillRect" => {
                let (x, y, w, h) = (a(0), a(1), a(2), a(3));
                self.with_ctx2d(node, |ctx, st| ctx.fill_rect(st, x, y, w, h));
            }
            "clearRect" => {
                let (x, y, w, h) = (a(0), a(1), a(2), a(3));
                self.with_ctx2d(node, |ctx, st| ctx.clear_rect(st, x, y, w, h));
            }
            "strokeRect" => {
                let (x, y, w, h) = (a(0), a(1), a(2), a(3));
                self.with_ctx2d(node, |ctx, st| ctx.stroke_rect(st, x, y, w, h));
            }
            "beginPath" => {
                self.with_ctx2d(node, |ctx, _| ctx.begin_path());
            }
            "moveTo" => {
                let (x, y) = (a(0), a(1));
                self.with_ctx2d(node, |ctx, _| ctx.move_to(x, y));
            }
            "lineTo" => {
                let (x, y) = (a(0), a(1));
                self.with_ctx2d(node, |ctx, _| ctx.line_to(x, y));
            }
            "closePath" => {
                self.with_ctx2d(node, |ctx, _| ctx.close_path());
            }
            "arc" => {
                let (cx, cy, r, a0, a1) = (a(0), a(1), a(2), a(3), a(4));
                self.with_ctx2d(node, |ctx, _| ctx.arc(cx, cy, r, a0, a1));
            }
            "rect" => {
                let (x, y, w, h) = (a(0), a(1), a(2), a(3));
                self.with_ctx2d(node, |ctx, _| {
                    ctx.move_to(x, y);
                    ctx.line_to(x + w, y);
                    ctx.line_to(x + w, y + h);
                    ctx.line_to(x, y + h);
                    ctx.close_path();
                });
            }
            "roundRect" => {
                let (x, y, w, h) = (a(0), a(1), a(2), a(3));
                self.with_ctx2d(node, |ctx, _| {
                    ctx.move_to(x, y);
                    ctx.line_to(x + w, y);
                    ctx.line_to(x + w, y + h);
                    ctx.line_to(x, y + h);
                    ctx.close_path();
                });
            }
            "fill" => {
                self.with_ctx2d(node, |ctx, st| ctx.fill(st));
            }
            "stroke" => {
                self.with_ctx2d(node, |ctx, st| ctx.stroke(st));
            }
            "createLinearGradient" | "createRadialGradient" => {
                let o = new_obj();
                o.borrow_mut().set("addColorStop", native("noop"));
                return Ok(Val::Obj(o));
            }
            "measureText" => {
                let t = self.arg_str(args, 0);
                let o = new_obj();
                o.borrow_mut().set("width", Val::Num(t.chars().count() as f64 * 7.0));
                return Ok(Val::Obj(o));
            }
            _ => {}
        }
        Ok(Val::Undef)
    }

    fn run_native(&mut self, id: &str, data: Option<&str>, this: Val, args: Vec<Val>) -> Result<Val, String> {
        match id {
            "noop" => Ok(Val::Undef),
            "console.log" => {
                let text = args.iter().map(val_to_str).collect::<Vec<_>>().join(" ");
                if self.logs.len() < 40 {
                    self.logs.push(text);
                }
                Ok(Val::Undef)
            }
            "alert" => {
                let text = self.arg_str(&args, 0);
                self.notice = text.clone();
                if self.logs.len() < 40 {
                    self.logs.push(format!("alert: {}", text));
                }
                Ok(Val::Undef)
            }
            "setTimeout" | "setInterval" => {
                let f = args.get(0).cloned().unwrap_or(Val::Undef);
                let ms = self.arg_num(&args, 1).max(0.0);
                let extra: Vec<Val> = args.iter().skip(2).cloned().collect();
                let nid = self.next_timer;
                self.next_timer = self.next_timer.wrapping_add(1).max(1);
                let now = self.now_ms();
                self.timers.push(Timer {
                    id: nid,
                    func: f,
                    args: extra,
                    due: now + ms,
                    interval: if id == "setInterval" { Some(ms.max(1.0)) } else { None },
                    canceled: false,
                });
                Ok(Val::Num(nid as f64))
            }
            "clearTimeout" | "clearInterval" => {
                let tid = self.arg_num(&args, 0) as u32;
                for t in self.timers.iter_mut() {
                    if t.id == tid {
                        t.canceled = true;
                    }
                }
                Ok(Val::Undef)
            }
            "requestAnimationFrame" => {
                if let Some(f) = args.get(0).cloned() {
                    self.raf.push(f);
                }
                Ok(Val::Num(1.0))
            }
            "cancelAnimationFrame" => Ok(Val::Undef),
            "parseInt" => {
                let s = self.arg_str(&args, 0);
                let s = s.trim().to_string();
                let radix = self.arg_num(&args, 1) as i32;
                let (sign, rest) = if let Some(r) = s.strip_prefix('-') {
                    (-1.0, r.to_string())
                } else if let Some(r) = s.strip_prefix('+') {
                    (1.0, r.to_string())
                } else {
                    (1.0, s.clone())
                };
                let (radix, rest): (u32, String) = if radix == 0 {
                    if rest.starts_with("0x") || rest.starts_with("0X") {
                        (16, rest[2..].to_string())
                    } else {
                        (10, rest)
                    }
                } else if radix == 16 {
                    let r = rest.strip_prefix("0x").or_else(|| rest.strip_prefix("0X")).unwrap_or(&rest).to_string();
                    (16, r)
                } else {
                    (radix.clamp(2, 36) as u32, rest)
                };
                let mut val = 0.0f64;
                let mut any = false;
                for ch in rest.chars() {
                    if let Some(d) = ch.to_digit(radix) {
                        val = val * radix as f64 + d as f64;
                        any = true;
                    } else {
                        break;
                    }
                }
                Ok(Val::Num(if any { sign * val } else { f64::NAN }))
            }
            "parseFloat" => {
                let s = self.arg_str(&args, 0);
                let t: Vec<char> = s.trim().chars().collect();
                let mut end = 0usize;
                let mut seen_dot = false;
                let mut seen_e = false;
                for (i, c) in t.iter().enumerate() {
                    if i == 0 && (*c == '-' || *c == '+') {
                        end = 1;
                        continue;
                    }
                    if c.is_ascii_digit() {
                        end = i + 1;
                        continue;
                    }
                    if *c == '.' && !seen_dot && !seen_e {
                        seen_dot = true;
                        end = i + 1;
                        continue;
                    }
                    if (*c == 'e' || *c == 'E') && !seen_e && end > 0 {
                        seen_e = true;
                        end = i + 1;
                        continue;
                    }
                    if (*c == '-' || *c == '+') && i > 0 && (t[i - 1] == 'e' || t[i - 1] == 'E') {
                        end = i + 1;
                        continue;
                    }
                    break;
                }
                let raw: String = t[..end].iter().collect();
                Ok(Val::Num(raw.parse::<f64>().unwrap_or(f64::NAN)))
            }
            "isNaN" => Ok(Val::Bool(to_num(args.get(0).unwrap_or(&Val::Undef)).is_nan())),
            "isFinite" => Ok(Val::Bool(to_num(args.get(0).unwrap_or(&Val::Undef)).is_finite())),
            "Number" => Ok(Val::Num(if args.is_empty() { 0.0 } else { to_num(&args[0]) })),
            "String" => Ok(sv(&if args.is_empty() { String::new() } else { val_to_str(&args[0]) })),
            "Boolean" => Ok(Val::Bool(args.get(0).map(truthy).unwrap_or(false))),
            "typedArray" => {
                let items: Vec<Val> = match args.get(0) {
                    Some(Val::Arr(a)) => a.borrow().iter().map(|x| Val::Num(to_num(x))).collect(),
                    Some(Val::Num(n)) => vec![Val::Num(0.0); (*n).max(0.0).min(1e6) as usize],
                    Some(Val::Undef) | Some(Val::Null) | None => Vec::new(),
                    Some(other) => vec![Val::Num(to_num(other))],
                };
                Ok(new_arr(items))
            }
            "math.*" => self.math_fn(data.unwrap_or(""), &args),
            "json.stringify" => {
                if args.is_empty() {
                    return Ok(Val::Undef);
                }
                Ok(json_stringify(&args[0], 0).map(|s| Val::Str(Rc::new(s))).unwrap_or(Val::Undef))
            }
            "json.parse" => Ok(json_to_val(&self.arg_str(&args, 0))),
            "array.isArray" => Ok(Val::Bool(matches!(args.get(0), Some(Val::Arr(_))))),
            "array.from" => Ok(match args.get(0) {
                Some(Val::Arr(a)) => new_arr(a.borrow().clone()),
                Some(Val::Str(s)) => new_arr(s.chars().map(|c| Val::Str(Rc::new(c.to_string()))).collect()),
                _ => new_arr(Vec::new()),
            }),
            "object.keys" => Ok(match args.get(0) {
                Some(Val::Obj(o)) => new_arr(o.borrow().props.iter().map(|(k, _)| sv(k)).collect()),
                Some(Val::Arr(a)) => new_arr((0..a.borrow().len()).map(|i| Val::Num(i as f64)).collect()),
                _ => new_arr(Vec::new()),
            }),
            "date.now" => {
                let ms = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_millis() as f64).unwrap_or(0.0);
                Ok(Val::Num(ms))
            }
            "perf.now" => Ok(Val::Num(self.now_ms())),
            "str.method" => self.str_method(data.unwrap_or(""), this, args),
            "arr.method" => self.arr_method(data.unwrap_or(""), this, args),
            "num.method" => {
                let x = to_num(&this);
                match data.unwrap_or("") {
                    "toFixed" => {
                        let n = self.arg_num(&args, 0).clamp(0.0, 10.0) as usize;
                        Ok(sv(&format!("{:.*}", n, x)))
                    }
                    "toString" => {
                        let radix = self.arg_num(&args, 0) as u32;
                        if radix == 2 || radix == 8 || radix == 16 {
                            Ok(sv(&int_to_radix(x as i64, radix)))
                        } else {
                            Ok(sv(&num_str(x)))
                        }
                    }
                    _ => Ok(sv(&num_str(x))),
                }
            }
            "fn.method" => match data.unwrap_or("") {
                "call" => {
                    let t = args.get(0).cloned().unwrap_or(Val::Undef);
                    let rest = args.iter().skip(1).cloned().collect();
                    self.call_value(&this, t, rest)
                }
                "apply" => {
                    let t = args.get(0).cloned().unwrap_or(Val::Undef);
                    let rest = match args.get(1) {
                        Some(Val::Arr(a)) => a.borrow().clone(),
                        _ => Vec::new(),
                    };
                    self.call_value(&this, t, rest)
                }
                _ => Ok(sv("function () { [native code] }")),
            },
            "doc.getElementById" => {
                let id = self.arg_str(&args, 0);
                Ok(match self.dom.find_by_id(&id) {
                    Some(n) => Val::Elem(n),
                    None => Val::Null,
                })
            }
            "doc.querySelector" => {
                let sel = self.arg_str(&args, 0);
                Ok(match self.q_first(0, &sel) {
                    Some(n) => Val::Elem(n),
                    None => Val::Null,
                })
            }
            "doc.querySelectorAll" => {
                let sel = self.arg_str(&args, 0);
                let mut out = Vec::new();
                self.q_all(0, &sel, &mut out);
                Ok(new_arr(out))
            }
            "doc.createElement" => {
                let tag = self.arg_str(&args, 0).to_lowercase();
                let idx = self.create_node_detached(&tag);
                Ok(Val::Elem(idx))
            }
            "doc.createTextNode" => {
                let t = self.arg_str(&args, 0);
                let idx = self.dom.nodes.len();
                self.dom.nodes.push(Node { tag: "#text".to_string(), attrs: Vec::new(), children: Vec::new(), text: t, parent: None });
                Ok(Val::Elem(idx))
            }
            "doc.write" => {
                let html = self.arg_str(&args, 0);
                let b = self.dom.body;
                parse_html(&html, &mut self.dom, b);
                self.sync_canvases();
                self.dom.dirty = true;
                Ok(Val::Undef)
            }
            "doc.addEventListener" | "win.addEventListener" => {
                let ev = self.arg_str(&args, 0).to_lowercase();
                if let Some(f) = args.get(1).cloned() {
                    if ev == "load" || ev == "domcontentloaded" {
                        self.on_load.push(f);
                    } else {
                        self.handlers.entry((0, ev)).or_default().push(f);
                    }
                }
                Ok(Val::Undef)
            }
            "elem.method" => self.elem_method(data.unwrap_or(""), this, &args),
            "ctx.method" => self.ctx_method(data.unwrap_or(""), this, &args),
            "gl.method" => {
                let node = match this {
                    Val::WebGl(n) => n,
                    _ => return Ok(Val::Undef),
                };
                self.gl_call(node, data.unwrap_or(""), &args)
            }
            "grad.addColorStop" => Ok(Val::Undef),
            _ => Ok(Val::Undef),
        }
    }

    fn init_globals(&mut self) {
        let g = self.env.clone();
        let win = self.globals.clone();
        let console = new_obj();
        for m in ["log", "warn", "error", "info", "debug"] {
            console.borrow_mut().set(m, native("console.log"));
        }
        let math = new_obj();
        {
            let mut m = math.borrow_mut();
            m.set("PI", Val::Num(std::f64::consts::PI));
            m.set("E", Val::Num(std::f64::consts::E));
            m.set("LN2", Val::Num(std::f64::consts::LN_2));
            m.set("LN10", Val::Num(std::f64::consts::LN_10));
            m.set("SQRT2", Val::Num(std::f64::consts::SQRT_2));
            for f in ["floor", "ceil", "round", "trunc", "abs", "sqrt", "sin", "cos", "tan", "asin", "acos", "atan", "atan2", "pow", "min", "max", "random", "log", "log2", "log10", "exp", "sign"] {
                m.set(f, nmethod("math.*", f));
            }
        }
        let json = new_obj();
        json.borrow_mut().set("stringify", native("json.stringify"));
        json.borrow_mut().set("parse", native("json.parse"));
        let object = new_obj();
        object.borrow_mut().set("keys", native("object.keys"));
        let array = new_obj();
        array.borrow_mut().set("isArray", native("array.isArray"));
        array.borrow_mut().set("from", native("array.from"));
        let date = new_obj();
        date.borrow_mut().set("now", native("date.now"));
        let performance = new_obj();
        performance.borrow_mut().set("now", native("perf.now"));
        let doc = self.doc_obj.clone();
        {
            let mut d = doc.borrow_mut();
            d.set("getElementById", native("doc.getElementById"));
            d.set("querySelector", native("doc.querySelector"));
            d.set("querySelectorAll", native("doc.querySelectorAll"));
            d.set("createElement", native("doc.createElement"));
            d.set("createTextNode", native("doc.createTextNode"));
            d.set("write", native("doc.write"));
            d.set("addEventListener", native("doc.addEventListener"));
        }
        {
            let mut w = win.borrow_mut();
            w.set("document", Val::Obj(doc.clone()));
            w.set("console", Val::Obj(console.clone()));
            w.set("Math", Val::Obj(math.clone()));
            w.set("JSON", Val::Obj(json.clone()));
            w.set("Object", Val::Obj(object.clone()));
            w.set("Array", Val::Obj(array.clone()));
            w.set("Date", Val::Obj(date.clone()));
            w.set("performance", Val::Obj(performance.clone()));
            w.set("addEventListener", native("win.addEventListener"));
            w.set("setTimeout", native("setTimeout"));
            w.set("setInterval", native("setInterval"));
            w.set("clearTimeout", native("clearTimeout"));
            w.set("clearInterval", native("clearInterval"));
            w.set("requestAnimationFrame", native("requestAnimationFrame"));
            w.set("cancelAnimationFrame", native("cancelAnimationFrame"));
            w.set("alert", native("alert"));
            w.set("innerWidth", Val::Num(900.0));
            w.set("innerHeight", Val::Num(620.0));
            w.set("parseInt", native("parseInt"));
            w.set("parseFloat", native("parseFloat"));
            w.set("isNaN", native("isNaN"));
            w.set("isFinite", native("isFinite"));
            w.set("NaN", Val::Num(f64::NAN));
            w.set("Infinity", Val::Num(f64::INFINITY));
        }
        let win_val = Val::Obj(win);
        for (name, val) in [
            ("window", win_val.clone()),
            ("globalThis", win_val.clone()),
            ("self", win_val),
            ("document", Val::Obj(doc)),
            ("console", Val::Obj(console)),
            ("Math", Val::Obj(math)),
            ("JSON", Val::Obj(json)),
            ("Object", Val::Obj(object)),
            ("Array", Val::Obj(array)),
            ("Date", Val::Obj(date)),
            ("performance", Val::Obj(performance)),
        ] {
            g.declare(name, val);
        }
        for name in ["setTimeout", "setInterval", "clearTimeout", "clearInterval", "requestAnimationFrame", "cancelAnimationFrame", "alert", "parseInt", "parseFloat", "isNaN", "isFinite"] {
            g.declare(name, native(leak_name(name)));
        }
        g.declare("Number", native("Number"));
        g.declare("String", native("String"));
        g.declare("Boolean", native("Boolean"));
        for name in ["Float32Array", "Float64Array", "Int32Array", "Uint8Array", "Uint16Array", "Uint32Array", "Int16Array", "Int8Array"] {
            g.declare(name, native("typedArray"));
        }
        g.declare("NaN", Val::Num(f64::NAN));
        g.declare("Infinity", Val::Num(f64::INFINITY));
    }
}

fn int_to_radix(mut x: i64, radix: u32) -> String {
    if x == 0 {
        return "0".to_string();
    }
    let neg = x < 0;
    if neg {
        x = -x;
    }
    let digits = b"0123456789abcdefghijklmnopqrstuvwxyz";
    let mut out = Vec::new();
    let r = radix.clamp(2, 36) as i64;
    while x > 0 {
        out.push(digits[(x % r) as usize] as char);
        x /= r;
    }
    if neg {
        out.push('-');
    }
    out.iter().rev().collect()
}

/// Статические id для глобальных функций: строки известны заранее, утечка ограничена.
fn leak_name(name: &str) -> &'static str {
    match name {
        "setTimeout" => "setTimeout",
        "setInterval" => "setInterval",
        "clearTimeout" => "clearTimeout",
        "clearInterval" => "clearInterval",
        "requestAnimationFrame" => "requestAnimationFrame",
        "cancelAnimationFrame" => "cancelAnimationFrame",
        "alert" => "alert",
        "parseInt" => "parseInt",
        "parseFloat" => "parseFloat",
        "isNaN" => "isNaN",
        "isFinite" => "isFinite",
        "Number" => "Number",
        "String" => "String",
        "Boolean" => "Boolean",
        _ => "noop",
    }
}
