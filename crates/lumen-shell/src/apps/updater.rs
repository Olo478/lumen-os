//! Центр обновлений Lumen OS: проверка манифеста через curl, загрузка пакета,
//! проверка SHA-256, установка поверх rootfs и сохранение на энергонезависимом
//! носителе (/mnt/data или общая папка VMware /mnt/hgfs/*), чтобы lumen-init
//! применил обновление при следующей загрузке.

use std::cmp::Ordering;
use std::fs;
use std::path::{Component, Path, PathBuf};
use std::process::Command;
use std::sync::mpsc::{self, Receiver, TryRecvError};
use std::time::{Duration, Instant};

use lumen_ui::{Canvas, Font, Rect};

use crate::clock;
use crate::fonts::Fonts;
use crate::icons;
use crate::keys::{KeyEvent, KEY_ENTER};
use crate::theme::*;
use crate::ui;

const CURL: &str = "/usr/bin/curl";
const BUSYBOX: &str = "/bin/busybox";
const PERSIST_NAME: &str = ".lumen-update";
const CONF_FILE: &str = "/etc/lumen-update.conf";
const VERSION_FILE: &str = "/etc/lumen-version";
/// Встроенный адрес канала обновлений (подставляется сборкой build.py).
const BUILTIN_SERVER: &str = "https://github.com/Olo478/lumen-os/releases/latest/download/lumen-update.txt";
const FALLBACK_VERSION: &str = "1.2.0";
const MAX_PKG_SIZE: u64 = 100 * 1024 * 1024;
const DEFAULT_INTERVAL_MIN: u64 = 6 * 60;
const USER_AGENT: &str = "LumenUpdater/1.0";
const MARK: &str = "\n__LUMEN_UPD_META__\t";

#[derive(Clone, Debug)]
struct UpdateInfo {
    version: String,
    date: String,
    title: String,
    url: String,
    sha256: String,
    size: Option<u64>,
    notes: Vec<String>,
}

#[derive(Clone, Copy, Debug, PartialEq)]
enum Phase {
    Idle,
    Checking,
    UpToDate,
    Available,
    Downloading,
    Verifying,
    Installing,
    Installed,
    Error,
}

#[derive(Clone, Debug)]
struct InstallDone {
    version: String,
    saved_to: Option<String>,
    files: usize,
}

enum UpdateMsg {
    Checked(Result<UpdateInfo, String>),
    Stage(Phase),
    Done(Result<InstallDone, String>),
}

// ------------------------------------------------------------- утилиты ------

fn read_version() -> String {
    fs::read_to_string(VERSION_FILE)
        .ok()
        .map(|s| s.trim().to_string())
        .filter(|s| !s.is_empty())
        .unwrap_or_else(|| FALLBACK_VERSION.to_string())
}

fn parse_ver(s: &str) -> Vec<u64> {
    s.trim()
        .trim_start_matches(['v', 'V'])
        .split('.')
        .map(|p| {
            p.chars()
                .take_while(|c| c.is_ascii_digit())
                .collect::<String>()
                .parse::<u64>()
                .unwrap_or(0)
        })
        .collect()
}

fn version_cmp(a: &str, b: &str) -> Ordering {
    let pa = parse_ver(a);
    let pb = parse_ver(b);
    let n = pa.len().max(pb.len());
    for i in 0..n {
        let x = *pa.get(i).unwrap_or(&0);
        let y = *pb.get(i).unwrap_or(&0);
        match x.cmp(&y) {
            Ordering::Equal => continue,
            other => return other,
        }
    }
    Ordering::Equal
}

fn human_size(bytes: u64) -> String {
    if bytes >= 1024 * 1024 {
        format!("{:.1} МБ", bytes as f64 / (1024.0 * 1024.0))
    } else if bytes >= 1024 {
        format!("{:.1} КБ", bytes as f64 / 1024.0)
    } else {
        format!("{} Б", bytes)
    }
}

fn safe_ver(v: &str) -> String {
    let s: String = v
        .trim()
        .chars()
        .map(|c| {
            if c.is_ascii_alphanumeric() || c == '.' || c == '-' || c == '_' {
                c
            } else {
                '_'
            }
        })
        .collect();
    if s.is_empty() {
        "update".to_string()
    } else {
        s
    }
}

/// Человекочитаемое имя источника для окна: git-URL, GitHub API или хост.
fn source_label(url: &str) -> String {
    let u = url.trim();
    if u.is_empty() {
        return "не задан".to_string();
    }
    if let Some(pos) = u.find("://") {
        let rest = &u[pos + 3..];
        let host = rest.split('/').next().unwrap_or(rest);
        let path = &rest[host.len()..];
        let segs: Vec<&str> = path.split('/').filter(|s| !s.is_empty()).collect();
        if host.contains("github") && segs.len() >= 2 {
            return format!("GitHub · {}/{}/{}", host, segs[0], segs[1]);
        }
        return format!("{}{}", host, path);
    }
    u.to_string()
}

fn curl_cmd() -> Command {
    let mut c = Command::new(CURL);
    c.env("PATH", "/usr/local/bin:/usr/bin:/bin")
        .env("HOME", "/home/user");
    c
}

fn curl_hint(code: i32) -> &'static str {
    match code {
        6 => " — DNS-имя не найдено; проверьте DNS в «Настройки → Сеть»",
        7 => " — не удалось подключиться к серверу",
        28 => " — истекло время ожидания",
        35 | 60 => " — ошибка TLS/сертификата (проверьте дату и время)",
        47 => " — слишком много перенаправлений",
        63 => " — файл больше допустимого размера",
        _ => "",
    }
}

/// Абсолютный адрес пакета относительно адреса манифеста (если в манифесте
/// указан относительный путь).
fn resolve_pkg_url(manifest_url: &str, raw: &str) -> String {
    let raw = raw.trim();
    if raw.starts_with("http://") || raw.starts_with("https://") {
        return raw.to_string();
    }
    let base = manifest_url.split('#').next().unwrap_or(manifest_url);
    let origin_end = match base.find("://") {
        Some(p) => {
            let rest = &base[p + 3..];
            p + 3 + rest.find('/').unwrap_or(rest.len())
        }
        None => base.len(),
    };
    let origin = &base[..origin_end];
    if raw.starts_with('/') {
        return format!("{}{}", origin, raw);
    }
    let path = &base[origin_end..];
    let dir = match path.rfind('/') {
        Some(p) => &path[..p + 1],
        None => "/",
    };
    format!("{}{}{}", origin, dir, raw)
}

fn parse_manifest(text: &str, manifest_url: &str) -> Result<UpdateInfo, String> {
    let mut version = String::new();
    let mut date = String::new();
    let mut title = String::new();
    let mut url = String::new();
    let mut sha256 = String::new();
    let mut size: Option<u64> = None;
    let mut notes: Vec<String> = Vec::new();
    for line in text.lines() {
        let line = line.trim();
        if line.is_empty() || line.starts_with('#') {
            continue;
        }
        let Some((k, v)) = line.split_once('=') else {
            continue;
        };
        let key = k.trim().to_ascii_lowercase();
        let val = v.trim();
        match key.as_str() {
            "version" => version = val.to_string(),
            "date" => date = val.to_string(),
            "title" => title = val.to_string(),
            "url" => url = val.to_string(),
            "sha256" => sha256 = val.to_ascii_lowercase(),
            "size" => size = val.parse::<u64>().ok(),
            "notes" => {
                notes = val
                    .split('|')
                    .map(|s| {
                        s.trim()
                            .trim_start_matches(['*', '•', '-', '#', ' '])
                            .trim_end_matches('"')
                            .trim()
                            .to_string()
                    })
                    .filter(|s| !s.is_empty())
                    .collect()
            }
            _ => {}
        }
    }
    if version.is_empty() {
        return Err("в манифесте нет поля version".to_string());
    }
    if url.is_empty() {
        return Err("в манифесте нет поля url".to_string());
    }
    if sha256.len() != 64 || !sha256.chars().all(|c| c.is_ascii_hexdigit()) {
        return Err("в манифесте отсутствует корректный sha256 (64 hex-символа)".to_string());
    }
    let url = resolve_pkg_url(manifest_url, &url);
    if !(url.starts_with("http://") || url.starts_with("https://")) {
        return Err("адрес пакета в манифесте должен начинаться с http:// или https://".to_string());
    }
    if let Some(sz) = size {
        if sz > MAX_PKG_SIZE {
            return Err(format!(
                "пакет обновления {} больше допустимых 100 МБ",
                human_size(sz)
            ));
        }
    }
    if title.is_empty() {
        title = format!("Обновление {}", version);
    }
    Ok(UpdateInfo {
        version,
        date,
        title,
        url,
        sha256,
        size,
        notes,
    })
}

fn fetch_manifest(url: &str) -> Result<UpdateInfo, String> {
    let url = url.trim();
    if !(url.starts_with("http://") || url.starts_with("https://")) {
        return Err("Адрес сервера должен начинаться с http:// или https://".to_string());
    }
    let fmt = format!("{MARK}%{{http_code}}\t%{{url_effective}}");
    let run_curl = || {
        curl_cmd()
            .args([
                "-sS",
                "-L",
                "--max-time",
                "20",
                "--max-filesize",
                "262144",
                "--compressed",
                "-A",
                USER_AGENT,
                "--proto",
                "=http,https",
                "-w",
                &fmt,
                url,
            ])
            .output()
    };
    let mut out = run_curl();
    if let Ok(o) = &out {
        if !o.status.success() && matches!(o.status.code(), Some(35) | Some(60)) {
            // Похоже на сбитые часы («certificate is not yet valid»): синхронизируем
            // время и повторяем запрос манифеста один раз.
            if crate::timesync::sync(true, Some(url)) {
                out = run_curl();
            }
        }
    }
    let out = match out {
        Ok(o) => o,
        Err(e) => return Err(format!("curl не запустился: {}", e)),
    };
    let stdout = String::from_utf8_lossy(&out.stdout).to_string();
    let stderr = String::from_utf8_lossy(&out.stderr).trim().to_string();
    if !out.status.success() {
        let code = out.status.code().unwrap_or(-1);
        let first = stderr.lines().next().unwrap_or("");
        return Err(if first.is_empty() {
            format!("curl: код выхода {}{}", code, curl_hint(code))
        } else {
            format!("{}{}", first, curl_hint(code))
        });
    }
    let (body, meta) = match stdout.rfind(MARK) {
        Some(pos) => (
            stdout[..pos].to_string(),
            stdout[pos + MARK.len()..].trim().to_string(),
        ),
        None => (stdout.clone(), String::new()),
    };
    let mut parts = meta.splitn(2, '\t');
    let status: u16 = parts
        .next()
        .and_then(|s| s.trim().parse::<u16>().ok())
        .unwrap_or(0);
    let final_url = parts.next().unwrap_or("").trim().to_string();
    if status < 200 || status >= 300 {
        return Err(format!("сервер вернул HTTP {}", if status == 0 { 0 } else { status }));
    }
    if body.trim().is_empty() {
        return Err("сервер вернул пустой манифест".to_string());
    }
    let _ = final_url;
    parse_manifest(&body, url)
}

fn sha256_file(path: &str) -> Result<String, String> {
    let out = Command::new(BUSYBOX)
        .args(["sha256sum", path])
        .env("PATH", "/usr/local/bin:/usr/bin:/bin")
        .output()
        .map_err(|e| format!("sha256sum не запустился: {}", e))?;
    if !out.status.success() {
        let msg = String::from_utf8_lossy(&out.stderr).trim().to_string();
        return Err(format!(
            "sha256sum: {}",
            if msg.is_empty() { "ошибка" } else { &msg }
        ));
    }
    let s = String::from_utf8_lossy(&out.stdout);
    let hex = s.split_whitespace().next().unwrap_or("").to_ascii_lowercase();
    if hex.len() != 64 || !hex.chars().all(|c| c.is_ascii_hexdigit()) {
        return Err("sha256sum вернул неожиданный результат".to_string());
    }
    Ok(hex)
}

/// Проверяет каталог на запись и создаёт в нём `.lumen-update`.
fn probe_storage(base: &Path) -> Option<PathBuf> {
    let dir = base.join(PERSIST_NAME);
    fs::create_dir_all(&dir).ok()?;
    let probe = dir.join(".write-test");
    fs::write(&probe, b"ok").ok()?;
    let _ = fs::remove_file(&probe);
    Some(dir)
}

fn is_mount_point(target: &str) -> bool {
    if let Ok(mounts) = fs::read_to_string("/proc/mounts") {
        for line in mounts.lines() {
            let mut it = line.split_whitespace();
            let _ = it.next();
            if it.next() == Some(target) {
                return true;
            }
        }
    }
    false
}

/// Энергонезависимое хранилище: смонтированный диск данных /mnt/data (QEMU)
/// или первая доступная для записи общая папка VMware /mnt/hgfs/<папка>.
/// Обычная папка /mnt/data в ОЗУ хранилищем не считается.
fn persistent_dir() -> Option<PathBuf> {
    let data = Path::new("/mnt/data");
    if data.is_dir() && is_mount_point("/mnt/data") {
        if let Some(d) = probe_storage(data) {
            return Some(d);
        }
    }
    if let Ok(rd) = fs::read_dir("/mnt/hgfs") {
        let mut dirs: Vec<PathBuf> = rd
            .flatten()
            .map(|e| e.path())
            .filter(|p| p.is_dir())
            .collect();
        dirs.sort();
        for d in dirs {
            if let Some(s) = probe_storage(&d) {
                return Some(s);
            }
        }
    }
    None
}

fn load_server() -> String {
    if let Ok(s) = fs::read_to_string(CONF_FILE) {
        for line in s.lines() {
            let line = line.trim();
            if line.is_empty() || line.starts_with('#') {
                continue;
            }
            if let Some((k, v)) = line.split_once('=') {
                let k = k.trim();
                if (k.eq_ignore_ascii_case("server") || k.eq_ignore_ascii_case("url"))
                    && !v.trim().is_empty()
                {
                    return v.trim().to_string();
                }
            }
        }
    }
    BUILTIN_SERVER.to_string()
}

/// Рекурсивно копирует файлы из распакованного пакета поверх `/`: файлы
/// заменяются атомарно через rename (это позволяет обновлять и запущенные
/// бинарники), каталоги создаются при необходимости.
fn overlay_walk(root: &Path, dir: &Path, dst: &Path, count: &mut usize) -> Result<(), String> {
    let rd = fs::read_dir(dir).map_err(|e| format!("чтение {}: {}", dir.display(), e))?;
    for ent in rd {
        let ent = ent.map_err(|e| e.to_string())?;
        let path = ent.path();
        let rel = path
            .strip_prefix(root)
            .map_err(|e| e.to_string())?
            .to_path_buf();
        if rel.components().any(|c| {
            matches!(
                c,
                Component::ParentDir | Component::RootDir | Component::Prefix(_)
            )
        }) || rel.as_os_str().is_empty()
        {
            return Err(format!("недопустимый путь в пакете: {}", rel.display()));
        }
        let target = dst.join(&rel);
        let ft = ent.file_type().map_err(|e| e.to_string())?;
        if ft.is_dir() {
            fs::create_dir_all(&target)
                .map_err(|e| format!("каталог {}: {}", target.display(), e))?;
            overlay_walk(root, &path, dst, count)?;
        } else if ft.is_symlink() {
            let link = fs::read_link(&path).map_err(|e| e.to_string())?;
            let _ = fs::remove_file(&target);
            std::os::unix::fs::symlink(&link, &target)
                .map_err(|e| format!("симлинк {}: {}", target.display(), e))?;
            *count += 1;
        } else if ft.is_file() {
            if let Some(parent) = target.parent() {
                fs::create_dir_all(parent)
                    .map_err(|e| format!("каталог {}: {}", parent.display(), e))?;
            }
            let tmp = target.with_file_name(format!(
                ".{}.lumen-new",
                ent.file_name().to_string_lossy()
            ));
            fs::copy(&path, &tmp).map_err(|e| format!("копирование {}: {}", target.display(), e))?;
            if let Ok(meta) = fs::metadata(&path) {
                let _ = fs::set_permissions(&tmp, meta.permissions());
            }
            // /init — программа PID 1: даже если в пакете она пришла без +x,
            // система должна остаться загружаемой.
            if rel == Path::new("init") {
                use std::os::unix::fs::PermissionsExt;
                let _ = fs::set_permissions(&tmp, fs::Permissions::from_mode(0o755));
            }
            fs::rename(&tmp, &target).map_err(|e| format!("замена {}: {}", target.display(), e))?;
            *count += 1;
        }
    }
    Ok(())
}

fn download_package(url: &str, out_part: &str) -> Result<u64, String> {
    let _ = fs::remove_file(out_part);
    let fmt = format!("{MARK}%{{http_code}}");
    let max_fs = (MAX_PKG_SIZE + 1).to_string();
    let run_curl = || {
        curl_cmd()
            .args([
                "-sS",
                "-L",
                "--max-time",
                "600",
                "--max-filesize",
                &max_fs,
                "--proto",
                "=http,https",
                "-A",
                USER_AGENT,
                "-o",
                out_part,
                "-w",
                &fmt,
                url,
            ])
            .output()
    };
    let mut out = run_curl();
    if let Ok(o) = &out {
        if !o.status.success() && matches!(o.status.code(), Some(35) | Some(60)) {
            if crate::timesync::sync(true, Some(url)) {
                let _ = fs::remove_file(out_part);
                out = run_curl();
            }
        }
    }
    let out = match out {
        Ok(o) => o,
        Err(e) => return Err(format!("curl не запустился: {}", e)),
    };
    let stdout = String::from_utf8_lossy(&out.stdout).to_string();
    let stderr = String::from_utf8_lossy(&out.stderr).trim().to_string();
    if !out.status.success() {
        let _ = fs::remove_file(out_part);
        let code = out.status.code().unwrap_or(-1);
        let first = stderr.lines().next().unwrap_or("");
        return Err(if first.is_empty() {
            format!("curl: код выхода {}{}", code, curl_hint(code))
        } else {
            format!("{}{}", first, curl_hint(code))
        });
    }
    let status: u16 = match stdout.rfind(MARK) {
        Some(pos) => stdout[pos + MARK.len()..]
            .trim()
            .parse::<u16>()
            .unwrap_or(0),
        None => 0,
    };
    if status < 200 || status >= 300 {
        let _ = fs::remove_file(out_part);
        return Err(format!("сервер вернул HTTP {}", status));
    }
    match fs::metadata(out_part) {
        Ok(m) if m.len() > 0 => Ok(m.len()),
        _ => {
            let _ = fs::remove_file(out_part);
            Err("сервер вернул пустой файл".to_string())
        }
    }
}

fn install_package(
    info: &UpdateInfo,
    tx: &mpsc::Sender<UpdateMsg>,
    part_path: &str,
    final_path: &str,
) -> Result<InstallDone, String> {
    let _ = tx.send(UpdateMsg::Stage(Phase::Verifying));
    let sha = match sha256_file(part_path) {
        Ok(s) => s,
        Err(e) => {
            let _ = fs::remove_file(part_path);
            return Err(e);
        }
    };
    if sha != info.sha256 {
        let _ = fs::remove_file(part_path);
        return Err(format!(
            "SHA-256 не совпадает: получено {}…, ожидалось {}…",
            &sha[..12.min(sha.len())],
            &info.sha256[..12.min(info.sha256.len())]
        ));
    }
    if let Some(sz) = info.size {
        if let Ok(meta) = fs::metadata(part_path) {
            if meta.len() != sz {
                let _ = fs::remove_file(part_path);
                return Err(format!(
                    "размер файла ({}) не совпадает с манифестом ({})",
                    meta.len(),
                    sz
                ));
            }
        }
    }
    let _ = tx.send(UpdateMsg::Stage(Phase::Installing));
    let tmpdir = format!("/tmp/lumen-upd-{}", safe_ver(&info.version));
    let _ = fs::remove_dir_all(&tmpdir);
    fs::create_dir_all(&tmpdir).map_err(|e| format!("не удалось создать {}: {}", tmpdir, e))?;
    let out = Command::new(BUSYBOX)
        .args(["tar", "-xzf", part_path, "-C", &tmpdir])
        .env("PATH", "/usr/local/bin:/usr/bin:/bin")
        .output()
        .map_err(|e| format!("tar не запустился: {}", e))?;
    if !out.status.success() {
        let msg = String::from_utf8_lossy(&out.stderr).trim().to_string();
        let _ = fs::remove_dir_all(&tmpdir);
        let _ = fs::remove_file(part_path);
        return Err(format!(
            "tar: {}",
            if msg.is_empty() {
                "ошибка распаковки пакета".to_string()
            } else {
                msg
            }
        ));
    }
    let mut files = 0usize;
    let apply = overlay_walk(Path::new(&tmpdir), Path::new(&tmpdir), Path::new("/"), &mut files);
    let _ = fs::remove_dir_all(&tmpdir);
    if let Err(e) = apply {
        let _ = fs::remove_file(part_path);
        return Err(format!("установка файлов: {}", e));
    }
    let saved_to = if final_path != part_path {
        fs::rename(part_path, final_path)
            .map_err(|e| format!("сохранение пакета {}: {}", final_path, e))?;
        Some(final_path.to_string())
    } else {
        let _ = fs::remove_file(part_path);
        None
    };
    let ver = read_version();
    Ok(InstallDone {
        version: if ver.is_empty() { info.version.clone() } else { ver },
        saved_to,
        files,
    })
}

fn wrap_text(font: &Font, text: &str, max_w: i32) -> Vec<String> {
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
    lines
}

// ------------------------------------------------------------ приложение ----

#[derive(Clone, Debug)]
struct HistoryEntry {
    version: String,
    date: String,
    title: String,
}

fn history_path() -> Option<PathBuf> {
    persistent_dir().map(|d| d.join("history.txt"))
}

fn load_history() -> Vec<HistoryEntry> {
    let mut out = Vec::new();
    if let Some(p) = history_path() {
        if let Ok(s) = fs::read_to_string(p) {
            for line in s.lines() {
                let parts: Vec<&str> = line.split('|').collect();
                if parts.len() >= 3 {
                    out.push(HistoryEntry {
                        version: parts[0].trim().to_string(),
                        date: parts[1].trim().to_string(),
                        title: parts[2].trim().to_string(),
                    });
                }
            }
        }
    }
    out
}

fn save_history(list: &[HistoryEntry]) {
    if let Some(p) = history_path() {
        let mut s = String::new();
        for h in list {
            s.push_str(&format!("{}|{}|{}\n", h.version, h.date, h.title));
        }
        let _ = fs::write(p, s);
    }
}

pub struct UpdateApp {
    server: String,
    phase: Phase,
    update: Option<UpdateInfo>,
    installed: Option<InstallDone>,
    error: String,
    error_check: bool,
    server_ver: String,
    checked_at: String,
    current_version: String,
    rx: Option<Receiver<UpdateMsg>>,
    log: Vec<String>,
    history: Vec<HistoryEntry>,
    storage: Option<String>,
    total_size: u64,
    downloaded: u64,
    part_path: Option<String>,
    last_progress: Instant,
    last_auto_check: Instant,
    auto_interval: Duration,
    pub reboot_request: bool,
    snoozed: bool,
}

impl UpdateApp {
    pub fn new() -> UpdateApp {
        let current_version = read_version();
        let storage = persistent_dir();
        let server = load_server();
        let history = load_history();
        let mut app = UpdateApp {
            server,
            phase: Phase::Idle,
            update: None,
            installed: None,
            error: String::new(),
            error_check: false,
            server_ver: String::new(),
            checked_at: String::new(),
            current_version: current_version.clone(),
            rx: None,
            log: Vec::new(),
            history,
            storage: storage.as_ref().map(|p| p.display().to_string()),
            total_size: 0,
            downloaded: 0,
            part_path: None,
            last_progress: Instant::now(),
            last_auto_check: Instant::now() - Duration::from_secs(3600),
            auto_interval: Duration::from_secs(DEFAULT_INTERVAL_MIN * 60),
            reboot_request: false,
            snoozed: false,
        };
        app.push_log(&format!("Lumen OS {} · центр обновлений", current_version));
        // Как в Windows Update: проверка запускается сама при открытии окна.
        app.start_check(true);
        app
    }

    fn push_log(&mut self, msg: &str) {
        let t = clock::fmt_hhmm(clock::now_local());
        self.log.push(format!("{}  {}", t, msg));
        if self.log.len() > 40 {
            let extra = self.log.len() - 40;
            self.log.drain(0..extra);
        }
    }

    fn busy(&self) -> bool {
        matches!(
            self.phase,
            Phase::Checking | Phase::Downloading | Phase::Verifying | Phase::Installing
        )
    }

    fn start_check(&mut self, auto: bool) {
        if self.busy() || self.phase == Phase::Installed {
            return;
        }
        let server = self.server.trim().to_string();
        if server.is_empty() {
            self.error =
                "Источник обновлений не настроен: укажите server=… в /etc/lumen-update.conf"
                    .to_string();
            self.error_check = true;
            self.phase = Phase::Error;
            self.update = None;
            self.push_log(&format!("Ошибка проверки: {}", self.error));
            return;
        }
        if !(server.starts_with("http://") || server.starts_with("https://")) {
            self.error = "Адрес источника обновлений должен начинаться с http:// или https://"
                .to_string();
            self.error_check = true;
            self.phase = Phase::Error;
            self.update = None;
            self.push_log(&format!("Ошибка проверки: {}", self.error));
            return;
        }
        self.update = None;
        self.error.clear();
        self.error_check = false;
        self.phase = Phase::Checking;
        self.current_version = read_version();
        self.last_auto_check = Instant::now();
        if auto {
            self.push_log("Автоматическая проверка обновлений…");
        } else {
            self.push_log("Проверка обновлений…");
        }
        let (tx, rx) = mpsc::channel();
        std::thread::spawn(move || {
            let res = fetch_manifest(&server);
            let _ = tx.send(UpdateMsg::Checked(res));
        });
        self.rx = Some(rx);
    }

    fn start_install(&mut self) {
        if self.busy() || self.phase == Phase::Installed {
            return;
        }
        let info = match self.update.clone() {
            Some(i) => i,
            None => return,
        };
        if let Some(sz) = info.size {
            if sz > MAX_PKG_SIZE {
                self.error = format!(
                    "Пакет обновления {} больше допустимых 100 МБ",
                    human_size(sz)
                );
                self.error_check = false;
                self.phase = Phase::Error;
                self.push_log(&format!("Ошибка установки: {}", self.error));
                return;
            }
        }
        let store = persistent_dir();
        self.storage = store.as_ref().map(|p| p.display().to_string());
        let fname = format!("{}.tar.gz", safe_ver(&info.version));
        let (part_path, final_path) = match &store {
            Some(dir) => (dir.join(format!("{}.part", fname)), dir.join(&fname)),
            None => (
                PathBuf::from(format!("/tmp/{}.part", fname)),
                PathBuf::from(format!("/tmp/{}", fname)),
            ),
        };
        let part_s = part_path.to_string_lossy().to_string();
        let final_s = final_path.to_string_lossy().to_string();
        self.phase = Phase::Downloading;
        self.update = Some(info.clone());
        self.installed = None;
        self.error.clear();
        self.error_check = false;
        self.snoozed = false;
        self.total_size = info.size.unwrap_or(0);
        self.downloaded = 0;
        self.last_progress = Instant::now();
        self.part_path = Some(part_s.clone());
        self.push_log(&format!("Загрузка {}", info.url));
        let (tx, rx) = mpsc::channel();
        std::thread::spawn(move || match download_package(&info.url, &part_s) {
            Err(e) => {
                let _ = tx.send(UpdateMsg::Done(Err(e)));
            }
            Ok(_) => {
                let res = install_package(&info, &tx, &part_s, &final_s);
                let _ = tx.send(UpdateMsg::Done(res));
            }
        });
        self.rx = Some(rx);
    }

    pub fn poll(&mut self) -> bool {
        let mut changed = false;
        if let Some(rx) = self.rx.take() {
            let mut keep = true;
            loop {
                match rx.try_recv() {
                    Ok(UpdateMsg::Stage(ph)) => {
                        if ph == Phase::Verifying {
                            self.push_log("Проверка SHA-256…");
                        } else if ph == Phase::Installing {
                            self.push_log("Распаковка и установка…");
                        }
                        self.phase = ph;
                        changed = true;
                    }
                    Ok(UpdateMsg::Checked(res)) => {
                        keep = false;
                        self.current_version = read_version();
                        match res {
                            Ok(info) => {
                                self.server_ver = info.version.clone();
                                self.checked_at = clock::fmt_hhmm(clock::now_local());
                                self.error.clear();
                                self.error_check = false;
                                if version_cmp(&info.version, &self.current_version)
                                    == Ordering::Greater
                                {
                                    let sz = info
                                        .size
                                        .map(human_size)
                                        .unwrap_or_else(|| "размер не указан".to_string());
                                    self.push_log(&format!(
                                        "Доступно обновление {} · {}",
                                        info.version, sz
                                    ));
                                    self.update = Some(info);
                                    self.phase = Phase::Available;
                                } else {
                                    self.push_log(&format!(
                                        "Обновлений нет: на сервере {}, установлена {}",
                                        info.version, self.current_version
                                    ));
                                    self.update = None;
                                    self.phase = Phase::UpToDate;
                                }
                            }
                            Err(e) => {
                                self.push_log(&format!("Ошибка проверки: {}", e));
                                self.error = e;
                                self.error_check = true;
                                self.update = None;
                                self.phase = Phase::Error;
                            }
                        }
                        changed = true;
                        break;
                    }
                    Ok(UpdateMsg::Done(res)) => {
                        keep = false;
                        self.part_path = None;
                        self.downloaded = 0;
                        match res {
                            Ok(done) => {
                                self.current_version = read_version();
                                let saved = done.saved_to.clone().unwrap_or_else(|| {
                                    "только в ОЗУ (до перезагрузки)".to_string()
                                });
                                self.push_log(&format!(
                                    "Обновление {} установлено: файлов {}",
                                    done.version, done.files
                                ));
                                self.push_log(&format!("Пакет сохранён: {}", saved));
                                let (date, title) = self
                                    .update
                                    .as_ref()
                                    .map(|i| (i.date.clone(), i.title.clone()))
                                    .unwrap_or_else(|| {
                                        (String::new(), format!("Обновление {}", done.version))
                                    });
                                self.history.push(HistoryEntry {
                                    version: done.version.clone(),
                                    date,
                                    title,
                                });
                                save_history(&self.history);
                                self.installed = Some(done);
                                self.update = None;
                                self.snoozed = false;
                                self.error.clear();
                                self.error_check = false;
                                self.phase = Phase::Installed;
                            }
                            Err(e) => {
                                self.push_log(&format!("Ошибка установки: {}", e));
                                self.error = e;
                                self.error_check = false;
                                self.phase = Phase::Error;
                            }
                        }
                        changed = true;
                        break;
                    }
                    Err(TryRecvError::Empty) => break,
                    Err(TryRecvError::Disconnected) => {
                        keep = false;
                        break;
                    }
                }
            }
            if keep {
                self.rx = Some(rx);
            }
        }
        if self.phase == Phase::Downloading {
            if let Some(p) = self.part_path.clone() {
                if let Ok(meta) = fs::metadata(&p) {
                    let len = meta.len();
                    if len != self.downloaded
                        && self.last_progress.elapsed() >= Duration::from_millis(120)
                    {
                        self.downloaded = len;
                        self.last_progress = Instant::now();
                        changed = true;
                    }
                }
            }
        }
        // Фоновая автопроверка, пока окно открыто (как в Windows Update).
        if self.rx.is_none()
            && !self.busy()
            && matches!(self.phase, Phase::Idle | Phase::UpToDate | Phase::Error)
            && self.last_auto_check.elapsed() >= self.auto_interval
        {
            self.start_check(true);
            changed = true;
        }
        changed
    }

    // ---------- геометрия ----------
    fn check_btn(area: Rect) -> Rect {
        Rect::new(area.x + area.w - 28 - 216, area.y + 34, 216, 40)
    }
    fn hero_rect(area: Rect) -> Rect {
        Rect::new(area.x + 28, area.y + 114, area.w - 56, 190)
    }
    fn primary_btn(card: Rect) -> Rect {
        Rect::new(card.x + 20, card.bottom() - 50, 232, 38)
    }
    fn secondary_btn(card: Rect) -> Rect {
        Rect::new(card.x + 20 + 232 + 12, card.bottom() - 50, 110, 38)
    }
    fn history_rect(area: Rect) -> Rect {
        let top = area.y + 318;
        let h = (area.bottom() - 62 - top).max(80);
        Rect::new(area.x + 28, top, area.w - 56, h)
    }

    pub fn on_click(&mut self, x: i32, y: i32, area: Rect, _fonts: &Fonts) {
        let can_check = !self.busy() && self.phase != Phase::Installed;
        if can_check && Self::check_btn(area).contains(x, y) {
            self.start_check(false);
            return;
        }
        let card = Self::hero_rect(area);
        let primary = Self::primary_btn(card);
        let secondary = Self::secondary_btn(card);
        match self.phase {
            Phase::Available => {
                if primary.contains(x, y) {
                    self.start_install();
                }
            }
            Phase::Installed => {
                if primary.contains(x, y) {
                    self.reboot_request = true;
                } else if !self.snoozed && secondary.contains(x, y) {
                    self.snoozed = true;
                }
            }
            Phase::Error => {
                if primary.contains(x, y) {
                    if self.update.is_some() {
                        self.start_install();
                    } else {
                        self.start_check(false);
                    }
                }
            }
            _ => {}
        }
    }

    pub fn on_key(&mut self, ev: &KeyEvent, _area: Rect, _fonts: &Fonts) {
        if ev.code == KEY_ENTER && !self.busy() && self.phase != Phase::Installed {
            self.start_check(false);
        }
    }

    pub fn draw(
        &self,
        c: &mut Canvas,
        fonts: &Fonts,
        area: Rect,
        mouse: Option<(i32, i32)>,
        blink: bool,
    ) {
        if area.w < 480 || area.h < 440 {
            return;
        }
        c.fill_rect_clip(area.x, area.y, area.w, area.h, SURFACE, area);
        let x0 = area.x + 28;
        let w0 = area.w - 56;

        // --- шапка: иконка, версия, статус, кнопка проверки ---
        icons::update_icon(c, (x0 + 26) as f32, (area.y + 48) as f32, 52.0);
        let tx = x0 + 64;
        fonts
            .f13b
            .draw_clip(c, tx, area.y + 12, "ЦЕНТР ОБНОВЛЕНИЙ", TEXT_MUTE, Some(area));
        let ver_line = format!("Lumen OS {}", self.current_version);
        fonts.f30b.draw_clip(c, tx, area.y + 26, &ver_line, TEXT, Some(area));
        let (sub_col, sub_text): (u32, String) = match self.phase {
            Phase::Idle => (TEXT_DIM, "Проверьте наличие обновлений".to_string()),
            Phase::Checking => (
                ACCENT,
                if blink {
                    "Проверка обновлений···".to_string()
                } else {
                    "Проверка обновлений·".to_string()
                },
            ),
            Phase::UpToDate => (MINT, "Установлена последняя версия".to_string()),
            Phase::Available => (AMBER, "Доступно новое обновление".to_string()),
            Phase::Downloading => (ACCENT, "Загрузка обновления…".to_string()),
            Phase::Verifying => (ACCENT, "Проверка контрольной суммы…".to_string()),
            Phase::Installing => (ACCENT, "Установка обновления…".to_string()),
            Phase::Installed => (
                AMBER,
                if self.snoozed {
                    "Обновление установлено — перезагрузка отложена".to_string()
                } else {
                    "Обновление установлено — требуется перезагрузка".to_string()
                },
            ),
            Phase::Error => (
                AMBER,
                if self.error_check {
                    "Не удалось проверить обновления".to_string()
                } else {
                    "Не удалось установить обновление".to_string()
                },
            ),
        };
        let btn = Self::check_btn(area);
        let sub_w = (btn.x - tx - 16).max(120);
        fonts.f15.draw_clip(
            c,
            tx,
            area.y + 66,
            &ui::fit_text(&fonts.f15, &sub_text, sub_w),
            sub_col,
            Some(area),
        );
        let hov_check = matches!(mouse, Some((mx, my)) if btn.contains(mx, my));
        let can_check = !self.busy() && self.phase != Phase::Installed;
        ui::button(
            c,
            &fonts.f15b,
            btn,
            "Проверить обновления",
            ui::Btn::Ghost,
            hov_check,
            can_check,
        );
        c.fill_rect_clip(x0, area.y + 100, w0, 1, BORDER_SOFT, area);

        // --- карточка состояния ---
        let card = Self::hero_rect(area);
        c.round_rect_a_clip(card, 14.0, SURFACE_2, 0.95, area);
        c.round_rect_stroke(card, 14.0, BORDER_SOFT, 1.0);
        let cx0 = card.x + 20;
        let cw = card.w - 40;
        let primary = Self::primary_btn(card);
        let secondary = Self::secondary_btn(card);
        let hov_p = matches!(mouse, Some((mx, my)) if primary.contains(mx, my));
        let hov_s = matches!(mouse, Some((mx, my)) if secondary.contains(mx, my));
        match self.phase {
            Phase::Idle => {
                fonts
                    .f22b
                    .draw_clip(c, cx0, card.y + 16, "Обновления Lumen OS", TEXT, Some(card));
                let lines = [
                    "Проверка обновлений запускается автоматически при открытии окна.",
                    "Центр сравнит версию с источником, скачает пакет, проверит SHA-256 и установит его.",
                    "На диске данных или в общей папке VMware пакет сохранится, и lumen-init",
                    "применит обновление при следующей загрузке автоматически.",
                ];
                for (i, l) in lines.iter().enumerate() {
                    fonts.f13.draw_clip(
                        c,
                        cx0,
                        card.y + 54 + i as i32 * 20,
                        &ui::fit_text(&fonts.f13, l, cw),
                        TEXT_DIM,
                        Some(card),
                    );
                }
            }
            Phase::Checking => {
                fonts
                    .f22b
                    .draw_clip(c, cx0, card.y + 16, "Проверка обновлений…", TEXT, Some(card));
                fonts.f13.draw_clip(
                    c,
                    cx0,
                    card.y + 56,
                    "Связь с источником обновлений…",
                    TEXT_DIM,
                    Some(card),
                );
                let l2 = format!("Источник: {}", source_label(&self.server));
                fonts.f13.draw_clip(
                    c,
                    cx0,
                    card.y + 76,
                    &ui::fit_text(&fonts.f13, &l2, cw),
                    TEXT_MUTE,
                    Some(card),
                );
            }
            Phase::UpToDate => {
                fonts
                    .f22b
                    .draw_clip(c, cx0, card.y + 16, "У вас последняя версия", MINT, Some(card));
                let l1 = format!(
                    "Установлена Lumen OS {} · проверено в {}",
                    self.current_version, self.checked_at
                );
                fonts.f13.draw_clip(
                    c,
                    cx0,
                    card.y + 56,
                    &ui::fit_text(&fonts.f13, &l1, cw),
                    TEXT_DIM,
                    Some(card),
                );
                fonts.f13.draw_clip(
                    c,
                    cx0,
                    card.y + 76,
                    "Автоматическая проверка выполняется при открытии и каждые 6 часов.",
                    TEXT_DIM,
                    Some(card),
                );
                let l3 = format!("Источник: {}", source_label(&self.server));
                fonts.f13.draw_clip(
                    c,
                    cx0,
                    card.y + 96,
                    &ui::fit_text(&fonts.f13, &l3, cw),
                    TEXT_MUTE,
                    Some(card),
                );
            }
            Phase::Available => {
                if let Some(info) = &self.update {
                    fonts
                        .f13b
                        .draw_clip(c, cx0, card.y + 12, "ДОСТУПНО ОБНОВЛЕНИЕ", ACCENT, Some(card));
                    let title = format!("Lumen OS {}", info.version);
                    fonts.f22b.draw_clip(
                        c,
                        cx0,
                        card.y + 28,
                        &ui::fit_text(&fonts.f22b, &title, cw),
                        TEXT,
                        Some(card),
                    );
                    let mut meta: Vec<String> = Vec::new();
                    if !info.date.is_empty() {
                        meta.push(format!("от {}", info.date));
                    }
                    if let Some(sz) = info.size {
                        meta.push(human_size(sz));
                    }
                    meta.push(info.title.clone());
                    let meta_s = ui::fit_text(&fonts.f13, &meta.join(" · "), cw);
                    fonts
                        .f13
                        .draw_clip(c, cx0, card.y + 62, &meta_s, TEXT_DIM, Some(card));
                    let mut note_lines: Vec<String> = Vec::new();
                    for n in &info.notes {
                        for l in wrap_text(&fonts.f13, n, cw) {
                            note_lines.push(l);
                        }
                    }
                    let total_notes = note_lines.len();
                    for (i, l) in note_lines.iter().take(2).enumerate() {
                        let mut s = l.clone();
                        if i == 1 && total_notes > 2 {
                            s.push('…');
                        }
                        let s = ui::fit_text(&fonts.f13, &s, cw);
                        fonts
                            .f13
                            .draw_clip(c, cx0, card.y + 82 + i as i32 * 18, &s, TEXT_DIM, Some(card));
                    }
                    ui::button(
                        c,
                        &fonts.f15b,
                        primary,
                        "Скачать и установить",
                        ui::Btn::Primary,
                        hov_p,
                        true,
                    );
                }
            }
            Phase::Downloading | Phase::Verifying | Phase::Installing => {
                let title = match self.phase {
                    Phase::Downloading => "Загрузка обновления…",
                    Phase::Verifying => "Проверка SHA-256…",
                    _ => "Установка обновления…",
                };
                fonts.f22b.draw_clip(c, cx0, card.y + 16, title, TEXT, Some(card));
                if let Some(info) = &self.update {
                    let sub = format!("Lumen OS {} · {}", info.version, info.title);
                    fonts.f13.draw_clip(
                        c,
                        cx0,
                        card.y + 52,
                        &ui::fit_text(&fonts.f13, &sub, cw),
                        TEXT_DIM,
                        Some(card),
                    );
                }
                let bar = Rect::new(cx0, card.y + 86, cw, 12);
                c.round_rect(bar, 6.0, SURFACE_3);
                let frac = if self.phase == Phase::Downloading {
                    if self.total_size > 0 {
                        (self.downloaded as f32 / self.total_size as f32).clamp(0.0, 1.0)
                    } else {
                        0.0
                    }
                } else {
                    1.0
                };
                let fill_w = ((bar.w as f32) * frac).max(if frac > 0.0 { 6.0 } else { 0.0 }) as i32;
                if fill_w > 0 {
                    c.round_rect(
                        Rect::new(bar.x, bar.y, fill_w.min(bar.w), bar.h),
                        6.0,
                        if self.phase == Phase::Downloading {
                            ACCENT
                        } else {
                            MINT
                        },
                    );
                }
                let info_line = match self.phase {
                    Phase::Downloading => {
                        if self.total_size > 0 {
                            let pct = (frac * 100.0).round() as i32;
                            format!(
                                "Загружено {} из {} ({}%)",
                                human_size(self.downloaded),
                                human_size(self.total_size),
                                pct
                            )
                        } else {
                            format!("Загружено {}…", human_size(self.downloaded))
                        }
                    }
                    Phase::Verifying => {
                        let fname = self
                            .update
                            .as_ref()
                            .map(|i| format!("lumen-update-{}.tar.gz", safe_ver(&i.version)))
                            .unwrap_or_else(|| "пакета".to_string());
                        format!("Проверяется контрольная сумма файла {}", fname)
                    }
                    _ => "Распаковка пакета и применение файлов поверх системы…".to_string(),
                };
                fonts.f13.draw_clip(
                    c,
                    cx0,
                    card.y + 108,
                    &ui::fit_text(&fonts.f13, &info_line, cw),
                    TEXT_DIM,
                    Some(card),
                );
                fonts.f13.draw_clip(
                    c,
                    cx0,
                    card.y + 134,
                    "Пожалуйста, не выключайте компьютер.",
                    TEXT_MUTE,
                    Some(card),
                );
            }
            Phase::Installed => {
                fonts.f13b.draw_clip(
                    c,
                    cx0,
                    card.y + 12,
                    "ОБНОВЛЕНИЕ УСТАНОВЛЕНО",
                    MINT,
                    Some(card),
                );
                if let Some(done) = &self.installed {
                    let title = format!("Lumen OS {} · файлов: {}", done.version, done.files);
                    fonts.f22b.draw_clip(
                        c,
                        cx0,
                        card.y + 28,
                        &ui::fit_text(&fonts.f22b, &title, cw),
                        TEXT,
                        Some(card),
                    );
                    let line1 = match &done.saved_to {
                        Some(p) => format!("Пакет сохранён: {}", p),
                        None => "Энергонезависимого хранилища нет — изменения только в текущей сессии.".to_string(),
                    };
                    let line2 = if self.snoozed {
                        "Перезагрузка отложена — можно перезагрузить позже."
                    } else {
                        "Перезагрузите систему, чтобы завершить установку."
                    };
                    fonts.f13.draw_clip(
                        c,
                        cx0,
                        card.y + 64,
                        &ui::fit_text(&fonts.f13, &line1, cw),
                        TEXT_DIM,
                        Some(card),
                    );
                    fonts.f13.draw_clip(
                        c,
                        cx0,
                        card.y + 84,
                        &ui::fit_text(&fonts.f13, line2, cw),
                        TEXT_DIM,
                        Some(card),
                    );
                }
                ui::button(
                    c,
                    &fonts.f15b,
                    primary,
                    "Перезагрузить сейчас",
                    ui::Btn::Primary,
                    hov_p,
                    true,
                );
                if !self.snoozed {
                    ui::button(
                        c,
                        &fonts.f15b,
                        secondary,
                        "Позже",
                        ui::Btn::Ghost,
                        hov_s,
                        true,
                    );
                }
            }
            Phase::Error => {
                let title = if self.error_check {
                    "Не удалось проверить обновления"
                } else {
                    "Не удалось установить обновление"
                };
                fonts.f22b.draw_clip(c, cx0, card.y + 16, title, AMBER, Some(card));
                let lines = wrap_text(&fonts.f13, &self.error, cw);
                for (i, l) in lines.iter().take(3).enumerate() {
                    let mut s = l.clone();
                    if i == 2 && lines.len() > 3 {
                        s.push('…');
                    }
                    fonts.f13.draw_clip(
                        c,
                        cx0,
                        card.y + 54 + i as i32 * 18,
                        &ui::fit_text(&fonts.f13, &s, cw),
                        TEXT_DIM,
                        Some(card),
                    );
                }
                let label = if self.update.is_some() {
                    "Повторить установку"
                } else {
                    "Повторить"
                };
                ui::button(
                    c,
                    &fonts.f15b,
                    primary,
                    label,
                    ui::Btn::Primary,
                    hov_p,
                    !self.busy(),
                );
            }
        }

        // --- журнал обновлений ---
        let hr = Self::history_rect(area);
        c.round_rect_a_clip(hr, 14.0, SURFACE_2, 0.55, area);
        c.round_rect_stroke(hr, 14.0, BORDER_SOFT, 1.0);
        fonts.f13b.draw_clip(
            c,
            hr.x + 20,
            hr.y + 12,
            "ЖУРНАЛ ОБНОВЛЕНИЙ",
            TEXT_MUTE,
            Some(hr),
        );
        if self.history.is_empty() {
            fonts.f13.draw_clip(
                c,
                hr.x + 20,
                hr.y + 42,
                "Обновления ещё не устанавливались.",
                TEXT_MUTE,
                Some(hr),
            );
            fonts.f13.draw_clip(
                c,
                hr.x + 20,
                hr.y + 62,
                "Установленные обновления появятся здесь.",
                TEXT_MUTE,
                Some(hr),
            );
        } else {
            let mut y = hr.y + 40;
            let max_rows = ((hr.h - 48) / 24).max(1) as usize;
            for h in self.history.iter().rev().take(max_rows.min(4)) {
                let ver = format!("Lumen OS {}", h.version);
                fonts.f15b.draw_clip(c, hr.x + 20, y, &ver, TEXT, Some(hr));
                let vw = fonts.f15b.text_width(&ver);
                let title_x = hr.x + 20 + vw + 12;
                let date_w = if h.date.is_empty() {
                    0
                } else {
                    fonts.f13.text_width(&h.date) + 16
                };
                let max_tw = (hr.right() - 20 - date_w - title_x).max(40);
                let t = ui::fit_text(&fonts.f13, &h.title, max_tw);
                fonts
                    .f13
                    .draw_clip(c, title_x, y + 2, &t, TEXT_DIM, Some(hr));
                if !h.date.is_empty() {
                    fonts
                        .f13
                        .draw_right(c, hr.right() - 20, y + 2, &h.date, TEXT_MUTE, hr);
                }
                y += 24;
                if y + 18 > hr.bottom() {
                    break;
                }
            }
        }

        // --- подвал: источник и хранилище ---
        let src_line = format!("Источник: {}", source_label(&self.server));
        fonts.f13.draw_clip(
            c,
            x0,
            area.bottom() - 46,
            &ui::fit_text(&fonts.f13, &src_line, w0),
            TEXT_MUTE,
            Some(area),
        );
        let st_line = match &self.storage {
            Some(p) => format!("Хранилище обновлений: {}", p),
            None => {
                "Хранилище не найдено — обновление действует только до перезагрузки"
                    .to_string()
            }
        };
        fonts.f13.draw_clip(
            c,
            x0,
            area.bottom() - 25,
            &ui::fit_text(&fonts.f13, &st_line, w0),
            TEXT_MUTE,
            Some(area),
        );
    }
}
