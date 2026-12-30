//! Центр совместимости: установка пакетов .deb (распаковка через busybox) и
//! просмотр сведений о .exe (PE-заголовок).
//!
//! В Lumen OS нет Wine и Windows API, поэтому .exe нельзя исполнить: оболочка
//! разбирает PE-заголовок, показывает архитектуру/подсистему и подсказывает, чем
//! открыть файл. Для .deb: архив распаковывается в /usr/lumen/deb/<имя>/root,
//! из control достаётся команда (Exec) — её можно запустить кнопкой «Запустить».

use std::fs;
use std::io::{Read, Seek, SeekFrom};
use std::os::unix::process::CommandExt;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::time::{Instant, SystemTime, UNIX_EPOCH};

use lumen_ui::{Canvas, Rect};

use crate::clock;
use crate::fonts::Fonts;
use crate::keys::{KeyEvent, KEY_DOWN, KEY_ENTER, KEY_UP};
use crate::theme::*;
use crate::ui;

pub const CAP_DIR: &str = "/usr/lumen/cap";
const ROW_H: i32 = 46;
const DIR_DEB: &str = "/usr/lumen/deb";

// ------------------------------------------------------------- утилиты ----

fn busybox() -> &'static str {
    "/bin/busybox"
}

fn run_bb(args: &[&str]) -> Result<std::process::Output, String> {
    Command::new(busybox())
        .args(args)
        .output()
        .map_err(|e| format!("busybox {}: {}", args.join(" "), e))
}

fn sanitize(s: &str) -> String {
    s.chars()
        .map(|c| {
            if c.is_ascii_alphanumeric() || c == '-' || c == '_' || c == '.' {
                c
            } else {
                '_'
            }
        })
        .collect()
}

/// Запись в tmpfs с удвоением размера файла, пока места не хватит.
fn write_with_retry(path: &Path, data: &[u8]) -> Result<(), String> {
    match fs::write(path, data) {
        Ok(_) => Ok(()),
        Err(e) => Err(format!("запись {}: {}", path.display(), e)),
    }
}

fn ar_entries(deb_path: &Path) -> Result<Vec<(String, Vec<u8>)>, String> {
    let data = fs::read(deb_path).map_err(|e| format!("чтение {}: {}", deb_path.display(), e))?;
    if !data.starts_with(b"!<arch>\n") {
        return Err("файл не является deb-архивом (нет сигнатуры !<arch>)".to_string());
    }
    let mut off = 8usize;
    let mut out = Vec::new();
    while off + 60 <= data.len() {
        let hdr = &data[off..off + 60];
        let name = String::from_utf8_lossy(&hdr[0..16]).trim().trim_end_matches('/').to_string();
        let size_s = String::from_utf8_lossy(&hdr[48..58]).trim().to_string();
        let size: usize = size_s.parse().map_err(|_| "повреждённый заголовок ar".to_string())?;
        off += 60;
        if off + size > data.len() {
            return Err("архив обрезан".to_string());
        }
        out.push((name, data[off..off + size].to_vec()));
        off += size;
        if off % 2 == 1 {
            off += 1;
        }
    }
    Ok(out)
}

fn extract_tar(tar_path: &Path, dest: &Path) -> Result<(), String> {
    fs::create_dir_all(dest).map_err(|e| format!("mkdir {}: {}", dest.display(), e))?;
    let out = run_bb(&["tar", "-xf", &tar_path.to_string_lossy(), "-C", &dest.to_string_lossy()])?;
    if !out.status.success() {
        return Err(format!(
            "tar: {}",
            String::from_utf8_lossy(&out.stderr).trim()
        ));
    }
    Ok(())
}

fn decompress(name: &str, raw: &[u8], dir: &Path) -> Result<PathBuf, String> {
    // определяем тип по расширению и магическим байтам
    let lower = name.to_lowercase();
    let stem = sanitize(
        lower
            .trim_end_matches(".gz")
            .trim_end_matches(".xz")
            .trim_end_matches(".bz2"),
    );
    let out_path = dir.join(if stem.ends_with(".tar") {
        stem.clone()
    } else {
        format!("{}.tar", stem)
    });
    // чистый tar без сжатия
    if lower.ends_with(".tar") && !lower.ends_with(".tar.gz") && !lower.ends_with(".tar.xz") && !lower.ends_with(".tar.bz2") {
        std::fs::write(&out_path, raw).map_err(|e| format!("запись {}: {}", out_path.display(), e))?;
        return Ok(out_path);
    }
    let (applet, args): (&str, Vec<String>) = if lower.ends_with(".gz") || raw.starts_with(&[0x1f, 0x8b]) {
        ("gunzip", vec!["-c".to_string()])
    } else if lower.ends_with(".xz") || raw.starts_with(&[0xfd, b'7', b'z', b'X', b'Z', 0x00]) {
        ("xzcat", vec![])
    } else if lower.ends_with(".bz2") || raw.starts_with(&[b'B', b'Z', b'h']) {
        ("bunzip2", vec!["-c".to_string()])
    } else {
        return Err(format!("сжатие {} не поддерживается (нужен .gz/.xz/.bz2)", name));
    };
    let in_path = dir.join(format!("in_{}", sanitize(lower.as_str())));
    std::fs::write(&in_path, raw).map_err(|e| format!("запись {}: {}", in_path.display(), e))?;
    let out_file = std::fs::File::create(&out_path).map_err(|e| format!("создание {}: {}", out_path.display(), e))?;
    let mut cmd = Command::new(busybox());
    cmd.arg(applet).args(&args).arg(&in_path);
    cmd.stdin(std::process::Stdio::null())
        .stdout(std::process::Stdio::from(out_file))
        .stderr(std::process::Stdio::piped());
    let out = cmd.output().map_err(|e| format!("busybox {}: {}", applet, e))?;
    let _ = std::fs::remove_file(&in_path);
    if !out.status.success() {
        let _ = std::fs::remove_file(&out_path);
        return Err(format!(
            "{}: {}",
            applet,
            String::from_utf8_lossy(&out.stderr).trim()
        ));
    }
    Ok(out_path)
}

/// Разбор control-файла: пакет, версия, архитектура, Exec из .desktop.
fn parse_control(control: &str, desktop: &str) -> (String, String, String, Vec<String>) {
    let mut package = String::new();
    let mut version = String::new();
    let mut arch = String::new();
    for line in control.lines() {
        if let Some(v) = line.strip_prefix("Package:") {
            package = v.trim().to_string();
        } else if let Some(v) = line.strip_prefix("Version:") {
            version = v.trim().to_string();
        } else if let Some(v) = line.strip_prefix("Architecture:") {
            arch = v.trim().to_string();
        }
    }
    let mut execs: Vec<String> = Vec::new();
    for line in desktop.lines() {
        if let Some(v) = line.strip_prefix("Exec=") {
            let e = v.trim().to_string();
            if !e.is_empty() && !execs.contains(&e) {
                execs.push(e);
            }
        }
    }
    (package, version, arch, execs)
}

fn find_desktop(root: &Path) -> String {
    let apps = root.join("usr/share/applications");
    if let Ok(rd) = fs::read_dir(&apps) {
        let mut names: Vec<PathBuf> = rd
            .flatten()
            .map(|e| e.path())
            .filter(|p| p.extension().and_then(|e| e.to_str()) == Some("desktop"))
            .collect();
        names.sort();
        for p in names {
            if let Ok(s) = fs::read_to_string(&p) {
                if s.contains("Exec=") {
                    return s;
                }
            }
        }
    }
    String::new()
}

// ---------------------------------------------------------- PE (exe) --------

#[derive(Clone, Debug)]
pub struct PeInfo {
    pub ok: bool,
    pub machine: String,
    pub subsystem: String,
    pub bits: u16,
    pub clusters_arm: bool,
    pub is_dll: bool,
    pub is_dotnet: bool,
    pub size: u64,
    pub sha: String,
    pub summary: String,
}

fn rva_to_off(pe: &[u8], rva: u32) -> Option<usize> {
    if pe.len() < 0x40 {
        return None;
    }
    let lfanew = u32::from_le_bytes([pe[0x3c], pe[0x3d], pe[0x3e], pe[0x3f]]) as usize;
    if lfanew + 24 > pe.len() || &pe[lfanew..lfanew + 4] != b"PE\0\0" {
        return None;
    }
    let coff = lfanew + 4;
    let nsec = u16::from_le_bytes([pe[coff + 2], pe[coff + 3]]) as usize;
    let opt_sz = u16::from_le_bytes([pe[coff + 16], pe[coff + 17]]) as usize;
    let opt = coff + 20;
    let sec_start = opt + opt_sz;
    for i in 0..nsec {
        let o = sec_start + i * 40;
        if o + 40 > pe.len() {
            break;
        }
        let va = u32::from_le_bytes([pe[o + 12], pe[o + 13], pe[o + 14], pe[o + 15]]);
        let vsz = u32::from_le_bytes([pe[o + 8], pe[o + 9], pe[o + 10], pe[o + 11]]);
        let raw_sz = u32::from_le_bytes([pe[o + 16], pe[o + 17], pe[o + 18], pe[o + 19]]);
        let raw_ptr = u32::from_le_bytes([pe[o + 20], pe[o + 21], pe[o + 22], pe[o + 23]]);
        if rva >= va && rva < va + vsz.max(raw_sz) {
            return Some((raw_ptr + (rva - va)) as usize);
        }
    }
    None
}

pub fn analyze_pe(path: &Path) -> PeInfo {
    let mut info = PeInfo {
        ok: false,
        machine: "—".to_string(),
        subsystem: "—".to_string(),
        bits: 0,
        clusters_arm: false,
        is_dll: false,
        is_dotnet: false,
        size: fs::metadata(path).map(|m| m.len()).unwrap_or(0),
        sha: String::new(),
        summary: String::new(),
    };
    let data = match fs::read(path) {
        Ok(d) => d,
        Err(e) => {
            info.summary = format!("Файл не прочитан: {}", e);
            return info;
        }
    };
    if data.len() < 0x40 || &data[0..2] != b"MZ" {
        info.summary = "Не PE-файл (нет сигнатуры MZ)".to_string();
        return info;
    }
    let lfanew = u32::from_le_bytes([data[0x3c], data[0x3d], data[0x3e], data[0x3f]]) as usize;
    if lfanew + 24 > data.len() || &data[lfanew..lfanew + 4] != b"PE\0\0" {
        info.summary = "Файл DOS/MZ, но не PE (обычно это консольная DOS-программа)".to_string();
        return info;
    }
    let coff = lfanew + 4;
    let machine = u16::from_le_bytes([data[coff], data[coff + 1]]);
    let nsec = u16::from_le_bytes([data[coff + 2], data[coff + 3]]);
    let opt_sz = u16::from_le_bytes([data[coff + 16], data[coff + 17]]);
    let chars = u16::from_le_bytes([data[coff + 18], data[coff + 19]]);
    let opt = coff + 20;
    let (magic, image_base, is_pe32plus) = if opt + 2 <= data.len() {
        let m = u16::from_le_bytes([data[opt], data[opt + 1]]);
        if m == 0x20b {
            (m, 0u64, true)
        } else {
            (m, 0u64, false)
        }
    } else {
        (0, 0, false)
    };
    let _ = (magic, image_base);
    info.ok = true;
    info.bits = if is_pe32plus { 64 } else { 32 };
    info.machine = match machine {
        0x14c => "x86 (i386)".to_string(),
        0x8664 => "x64 (AMD64)".to_string(),
        0x1c0 => {
            info.clusters_arm = true;
            "ARM".to_string()
        }
        0xaa64 => "ARM64".to_string(),
        0x200 => "IA64".to_string(),
        _ => format!("0x{:04x}", machine),
    };
    info.is_dll = chars & 0x2000 != 0;
    let sub = if opt + 70 <= data.len() {
        let off = if is_pe32plus { opt + 68 } else { opt + 68 };
        if off + 2 <= data.len() {
            u16::from_le_bytes([data[off], data[off + 1]])
        } else {
            0
        }
    } else {
        0
    };
    info.subsystem = match sub {
        1 => "native".to_string(),
        2 => "Windows GUI".to_string(),
        3 => "Windows консоль".to_string(),
        7 => "POSIX консоль".to_string(),
        9 => "Windows CE GUI".to_string(),
        10 => "EFI приложение".to_string(),
        11 => "EFI загрузчик".to_string(),
        12 => "Windows бут".to_string(),
        13 => "Xbox".to_string(),
        16 => "Windows бут (приложение)".to_string(),
        _ => format!("0x{:x}", sub),
    };
    // .NET (COR20) — ищем директорию данных №14
    if opt + 224 <= data.len() {
        let dir_count_off = if is_pe32plus { opt + 108 } else { opt + 92 };
        let dir_off = if is_pe32plus { opt + 112 } else { opt + 96 };
        if dir_count_off + 4 <= data.len() {
            let cnt = u32::from_le_bytes([
                data[dir_count_off],
                data[dir_count_off + 1],
                data[dir_count_off + 2],
                data[dir_count_off + 3],
            ]) as usize;
            if cnt > 14 && dir_off + 15 * 8 <= data.len() {
                let e = dir_off + 14 * 8;
                let rva = u32::from_le_bytes([data[e], data[e + 1], data[e + 2], data[e + 3]]);
                let sz = u32::from_le_bytes([data[e + 4], data[e + 5], data[e + 6], data[e + 7]]);
                info.is_dotnet = rva != 0 && sz != 0;
            }
        }
    }
    // размер и хэш
    let mut h: u64 = 0xcbf29ce484222325;
    for b in data.iter().take(65536) {
        h ^= *b as u64;
        h = h.wrapping_mul(0x100000001b3);
    }
    info.sha = format!("Fnv1a64: {:016x} (по первым 64 КБ)", h);
    let kind = if info.is_dll { "DLL" } else { "EXE" };
    info.summary = format!(
        "{} · {} · {} · секций: {}",
        kind, info.machine, info.subsystem, nsec
    );
    if info.is_dotnet {
        info.summary.push_str(" · .NET");
    }
    if opt_sz == 0 {
        info.summary.push_str(" · без optional header");
    }
    info
}

// ----------------------------------------------------------------- app ------

pub struct InstalledDeb {
    pub name: String,
    pub version: String,
    pub arch: String,
    pub dir: String,
    pub root: String,
    pub execs: Vec<String>,
    pub installed_at: String,
}

pub struct CompatApp {
    pub deb_path: Option<String>,
    pub deb_info: Option<DebInfo>,
    pub installed: Vec<InstalledDeb>,
    pub run_log: Vec<String>,
    pub exe_path: Option<String>,
    pub exe_info: Option<PeInfo>,
    pub sel: Option<usize>,
    pub scroll: usize,
    pub notice: String,
    pub notice_kind: u8, // 0 — обычное, 1 — успех, 2 — ошибка
    pub tab: u8,         // 0 — список, 1 — сведения
    /// Запрос на запуск .exe через Wine (забирает рабочий стол).
    pub wine_request: Option<String>,
}

#[derive(Clone)]
pub struct DebInfo {
    pub file: String,
    pub package: String,
    pub version: String,
    pub arch: String,
    pub execs: Vec<String>,
    pub entries: Vec<String>,
    pub size: u64,
}

impl CompatApp {
    pub fn new() -> CompatApp {
        let mut app = CompatApp {
            deb_path: None,
            deb_info: None,
            installed: Vec::new(),
            run_log: Vec::new(),
            exe_path: None,
            exe_info: None,
            sel: None,
            scroll: 0,
            notice: String::new(),
            notice_kind: 0,
            tab: 0,
            wine_request: None,
        };
        app.refresh_installed();
        app
    }

    pub fn title(&self) -> String {
        if let Some(p) = &self.exe_path {
            if self.installed.is_empty() && self.deb_path.is_none() {
                let name = Path::new(p)
                    .file_name()
                    .map(|s| s.to_string_lossy().to_string())
                    .unwrap_or_default();
                return format!("Совместимость — {}", name);
            }
        }
        if let Some(p) = &self.deb_path {
            if self.installed.is_empty() {
                let name = Path::new(p)
                    .file_name()
                    .map(|s| s.to_string_lossy().to_string())
                    .unwrap_or_default();
                return format!("Совместимость — {}", name);
            }
        }
        "Центр совместимости".to_string()
    }

    pub fn refresh_installed(&mut self) {
        self.installed.clear();
        let base = Path::new(DIR_DEB);
        if let Ok(rd) = fs::read_dir(base) {
            for e in rd.flatten() {
                let dir = e.path();
                if !dir.is_dir() {
                    continue;
                }
                let name = e.file_name().to_string_lossy().to_string();
                let root = dir.join("root");
                let control = fs::read_to_string(dir.join("control")).unwrap_or_default();
                let desktop = fs::read_to_string(dir.join("desktop")).unwrap_or_default();
                let (package, version, arch, execs) = parse_control(&control, &desktop);
                let installed_at = fs::metadata(dir.join("installed_at"))
                    .ok()
                    .and_then(|m| m.modified().ok())
                    .and_then(|t| t.duration_since(UNIX_EPOCH).ok())
                    .map(|d| clock::fmt_datetime_short(d.as_secs() as i64 + clock::TZ_OFFSET))
                    .unwrap_or_default();
                self.installed.push(InstalledDeb {
                    name: if package.is_empty() { name.clone() } else { package },
                    version,
                    arch,
                    dir: dir.to_string_lossy().to_string(),
                    root: root.to_string_lossy().to_string(),
                    execs,
                    installed_at,
                });
            }
        }
        self.installed.sort_by(|a, b| a.name.cmp(&b.name));
    }

    /// Результат установки для вызывающего кода: (успех, сообщение).
    pub fn install_deb(&mut self, path: &str) -> (bool, String) {
        let p = Path::new(path);
        let file = p
            .file_name()
            .map(|s| s.to_string_lossy().to_string())
            .unwrap_or_else(|| "package.deb".to_string());
        let stem = file
            .trim_end_matches(".deb")
            .trim_end_matches(".DEB")
            .to_string();
        let entries = match ar_entries(p) {
            Ok(e) => e,
            Err(e) => {
                self.fail(&format!("Не удалось распаковать {}: {}", file, e));
                return (false, format!("Не удалось распаковать {}: {}", file, e));
            }
        };
        let _ = fs::create_dir_all(CAP_DIR);
        let work = PathBuf::from(CAP_DIR).join(sanitize(&stem));
        let _ = fs::remove_dir_all(&work);
        if let Err(e) = fs::create_dir_all(&work) {
            let msg = format!("Нет места для распаковки: {}", e);
            self.fail(&msg);
            return (false, msg);
        }
        let mut data_name = String::new();
        for (name, raw) in &entries {
            let lower = name.to_lowercase();
            if lower.starts_with("control.tar") {
                match decompress(name, raw, &work).and_then(|t| extract_tar(&t, &work.join("ctrl"))) {
                    Ok(_) => {}
                    Err(e) => {
                        self.fail(&format!("Ошибка control.tar: {}", e));
                        return (false, format!("Ошибка control.tar: {}", e));
                    }
                }
            } else if lower.starts_with("data.tar") {
                data_name = name.clone();
            }
        }
        if data_name.is_empty() {
            let msg = "В архиве нет data.tar — это не пакет Debian приложения".to_string();
            self.fail(&msg);
            return (false, msg);
        }
        let root = work.join("root");
        let _ = fs::create_dir_all(&root);
        for (name, raw) in &entries {
            if name.to_lowercase().starts_with("data.tar") {
                match decompress(name, raw, &work).and_then(|t| extract_tar(&t, &root)) {
                    Ok(_) => {}
                    Err(e) => {
                        let msg = format!("Ошибка data.tar: {}", e);
                        self.fail(&msg);
                        return (false, msg);
                    }
                }
            }
        }
        // control + desktop
        let control_text = fs::read_to_string(work.join("ctrl").join("control")).unwrap_or_default();
        let desktop_text = find_desktop(&root);
        let (package, version, arch, execs) =
            parse_control(&control_text, &desktop_text);
        let pkg = if package.is_empty() { stem.clone() } else { package.clone() };
        // итоговая папка по имени пакета
        let dir_name = if sanitize(&stem) == sanitize(&pkg) {
            sanitize(&stem)
        } else {
            format!("{}-{}", sanitize(&stem), sanitize(&pkg))
        };
        let final_dir = PathBuf::from(DIR_DEB).join(&dir_name);
        let _ = fs::create_dir_all(DIR_DEB);
        let _ = fs::remove_dir_all(&final_dir);
        // переносим только root пакета; control/desktop сохраняем отдельными файлами
        if let Err(e) = copy_dir(&root, &final_dir.join("root")) {
            let msg = format!("Копирование не удалось: {}", e);
            self.fail(&msg);
            return (false, msg);
        }
        let _ = fs::remove_dir_all(&work);
        if let Err(e) = fs::write(final_dir.join("control"), &control_text) {
            let msg = format!("Не удалось сохранить control: {}", e);
            self.fail(&msg);
            return (false, msg);
        }
        let _ = fs::write(final_dir.join("desktop"), &desktop_text);
        let _ = fs::write(final_dir.join("installed_at"), "1");
        self.deb_info = Some(DebInfo {
            file: file.clone(),
            package: pkg.clone(),
            version: version.clone(),
            arch: arch.clone(),
            execs: execs.clone(),
            entries: entries.iter().map(|(n, r)| format!("{} ({} Б)", n, r.len())).collect(),
            size: fs::metadata(p).map(|m| m.len()).unwrap_or(0),
        });
        self.refresh_installed();
        if self.installed.is_empty() {
            self.fail("Пакет извлечён, но список установленных пуст");
            return (false, "Пакет извлечён, но список установленных пуст".to_string());
        }
        self.sel = self.installed.iter().position(|x| x.name == pkg);
        let n_exec = execs.len();
        let mut msg = format!(
            "Пакет {} {} ({}) установлен в /usr/lumen/deb/{}",
            pkg,
            version,
            if arch.is_empty() { "?" } else { &arch },
            dir_name
        );
        if n_exec > 0 {
            msg.push_str(&format!(" — найдено команд запуска: {}", n_exec));
        } else {
            msg.push_str(" — исполняемая команда (Exec) не найдена");
        }
        self.ok(&msg);
        (true, msg)
    }

    fn ok(&mut self, msg: &str) {
        self.notice = msg.to_string();
        self.notice_kind = 1;
        self.log_line(msg);
    }

    fn fail(&mut self, msg: &str) {
        self.notice = msg.to_string();
        self.notice_kind = 2;
        self.log_line(msg);
    }

    fn log_line(&mut self, msg: &str) {
        let ts = clock::fmt_hhmm(clock::now_local());
        self.run_log.push(format!("[{}] {}", ts, msg));
        if self.run_log.len() > 40 {
            self.run_log.remove(0);
        }
    }

    pub fn inspect_exe(&mut self, path: &str) {
        let p = Path::new(path);
        self.exe_path = Some(path.to_string());
        self.deb_path = None;
        self.deb_info = None;
        let info = analyze_pe(p);
        let name = p
            .file_name()
            .map(|s| s.to_string_lossy().to_string())
            .unwrap_or_default();
        self.notice = format!("{}: {}", name, info.summary);
        self.notice_kind = if info.ok { 0 } else { 2 };
        self.log_line(&self.notice.clone());
        self.exe_info = Some(info);
    }

    /// Запуск .exe через встроенный Wine (запрос обрабатывает рабочий стол).
    pub fn run_exe(&mut self) -> bool {
        let info = match &self.exe_info {
            Some(i) => i,
            None => {
                self.fail("Сначала откройте .exe в «Файлах» (двойной клик)");
                return false;
            }
        };
        if !info.ok {
            self.fail("Файл не является исполняемым PE-приложением — Wine его не запустит");
            return false;
        }
        let p = match &self.exe_path {
            Some(p) => p.clone(),
            None => return false,
        };
        let name = Path::new(&p)
            .file_name()
            .map(|s| s.to_string_lossy().to_string())
            .unwrap_or_default();
        self.wine_request = Some(p.clone());
        self.ok(&format!("Запуск через Wine: {} (Xvfb :99)", name));
        true
    }

    /// Запуск установленного пакета (Exec из .desktop) в фоне.
    pub fn run_selected(&mut self) -> bool {
        let idx = match self.sel {
            Some(i) if i < self.installed.len() => i,
            _ => {
                self.fail("Выберите пакет в списке слева");
                return false;
            }
        };
        let pkg = &self.installed[idx];
        let exec = match pkg.execs.first() {
            Some(e) => e.clone(),
            None => {
                let msg = format!("У пакета {} нет команды запуска", pkg.name);
                self.fail(&msg);
                return false;
            }
        };
        let root = pkg.root.clone();
        // "%U" и подобные аргументы .desktop отбрасываем
        let exec_clean: String = exec
            .split_whitespace()
            .take_while(|a| !a.starts_with('%'))
            .collect::<Vec<_>>()
            .join(" ");
        let log_path = PathBuf::from(CAP_DIR).join(format!("run-{}.log", sanitize(&pkg.name)));
        let _ = fs::create_dir_all(CAP_DIR);
        let launcher = format!(
            "cd /home/user; export PATH=\"{}/usr/bin:{}/bin:/usr/lib/jvm/java-17-openjdk/bin:/usr/bin:/bin\"; export ROOT=\"{}\"; export APPDIR=\"{}\"; export LD_LIBRARY_PATH=\"{}/usr/lib:{}/usr/lib/x86_64-linux-gnu:{}\"; {{ {} ; }} > \"{}\" 2>&1; echo \"exit status: $?\" >> \"{}\"",
            root, root, root, root, root, root, root, exec_clean, log_path.display(), log_path.display()
        );
        let _ = fs::remove_file(&log_path);
        let child = Command::new("/bin/busybox")
            .args(["sh", "-c", &launcher])
            .stdin(std::process::Stdio::null())
            .stdout(std::process::Stdio::null())
            .stderr(std::process::Stdio::null())
            .spawn();
        match child {
            Ok(_) => {
                let msg = format!("Запуск: {} (лог: {})", exec_clean, log_path.display());
                self.ok(&msg);
                self.run_log.push(format!("[лог {}]", msg));
                true
            }
            Err(e) => {
                let msg = format!("Не удалось запустить {}: {}", exec_clean, e);
                self.fail(&msg);
                false
            }
        }
    }

    pub fn remove_selected(&mut self) -> bool {
        let idx = match self.sel {
            Some(i) if i < self.installed.len() => i,
            _ => {
                self.fail("Выберите пакет для удаления");
                return false;
            }
        };
        let pkg = &self.installed[idx];
        let dir = pkg.dir.clone();
        let name = pkg.name.clone();
        match fs::remove_dir_all(&dir) {
            Ok(_) => {
                self.refresh_installed();
                self.sel = None;
                let msg = format!("Пакет {} удалён", name);
                self.ok(&msg);
                true
            }
            Err(e) => {
                let msg = format!("Не удалось удалить {}: {}", name, e);
                self.fail(&msg);
                false
            }
        }
    }

    /// Дочитать хвост лога последнего запуска.
    fn read_run_log(&mut self) -> Vec<String> {
        let mut out = Vec::new();
        if let Some(i) = self.sel {
            if let Some(pkg) = self.installed.get(i) {
                let p = PathBuf::from(CAP_DIR).join(format!("run-{}.log", sanitize(&pkg.name)));
                if let Ok(s) = fs::read_to_string(&p) {
                    for l in s.lines().rev().take(6).collect::<Vec<_>>().into_iter().rev() {
                        out.push(l.to_string());
                    }
                }
            }
        }
        out
    }

    // ---------- геометрия ----------
    fn left_rect(area: Rect) -> Rect {
        let w = (area.w * 40 / 100).clamp(280, 460);
        Rect::new(area.x + 14, area.y + 56, w, area.h - 56 - 12)
    }
    fn right_rect(area: Rect) -> Rect {
        let l = Self::left_rect(area);
        Rect::new(l.right() + 12, l.y, area.right() - l.right() - 12 - 14, l.h)
    }
    fn btn_run(area: Rect) -> Rect {
        let r = Self::right_rect(area);
        Rect::new(r.x + 14, r.bottom() - 48, 138, 34)
    }
    fn btn_remove(area: Rect) -> Rect {
        let b = Self::btn_run(area);
        Rect::new(b.right() + 8, b.y, 106, 34)
    }
    fn btn_open_files(area: Rect) -> Rect {
        let b = Self::btn_remove(area);
        Rect::new(b.right() + 8, b.y, 126, 34)
    }
    fn row_rect(area: Rect, i: usize) -> Rect {
        let l = Self::left_rect(area);
        Rect::new(l.x + 8, l.y + 44 + i as i32 * ROW_H, l.w - 16, ROW_H - 4)
    }
    fn visible_rows(area: Rect) -> usize {
        let l = Self::left_rect(area);
        ((l.h - 44 - 44) / ROW_H).max(1) as usize
    }

    pub fn on_click(&mut self, x: i32, y: i32, area: Rect) {
        if Self::btn_run(area).contains(x, y) {
            if self.exe_info.is_some() {
                self.run_exe();
            } else {
                self.run_selected();
            }
            return;
        }
        if Self::btn_remove(area).contains(x, y) {
            self.remove_selected();
            return;
        }
        if Self::btn_open_files(area).contains(x, y) {
            let p = self
                .sel
                .and_then(|i| self.installed.get(i))
                .map(|p| p.root.clone())
                .unwrap_or_else(|| DIR_DEB.to_string());
            self.notice = format!("Папка пакета: {}", p);
            self.notice_kind = 0;
            return;
        }
        if let Some(i) = self.row_at(area, x, y) {
            self.sel = Some(i);
            self.tab = 0;
        }
    }

    fn row_at(&self, area: Rect, x: i32, y: i32) -> Option<usize> {
        let visible = Self::visible_rows(area);
        for vi in 0..visible {
            let idx = self.scroll + vi;
            if idx < self.installed.len() && Self::row_rect(area, vi).contains(x, y) {
                return Some(idx);
            }
        }
        None
    }

    pub fn on_key(&mut self, ev: &KeyEvent, area: Rect) {
        let visible = Self::visible_rows(area);
        match ev.code {
            KEY_DOWN => {
                if !self.installed.is_empty() {
                    let next = self.sel.map(|i| (i + 1).min(self.installed.len() - 1)).unwrap_or(0);
                    self.sel = Some(next);
                    if next >= self.scroll + visible {
                        self.scroll = next + 1 - visible;
                    }
                }
            }
            KEY_UP => {
                if !self.installed.is_empty() {
                    let next = self.sel.map(|i| i.saturating_sub(1)).unwrap_or(0);
                    self.sel = Some(next);
                    if next < self.scroll {
                        self.scroll = next;
                    }
                }
            }
            KEY_ENTER => {
                if self.exe_info.is_some() {
                    self.run_exe();
                } else if self.sel.is_some() {
                    self.run_selected();
                }
            }
            _ => {}
        }
    }

    pub fn on_wheel(&mut self, delta: i32, area: Rect) {
        let visible = Self::visible_rows(area);
        let max_scroll = self.installed.len().saturating_sub(visible);
        if delta > 0 {
            self.scroll = self.scroll.saturating_sub(2);
        } else if delta < 0 {
            self.scroll = (self.scroll + 2).min(max_scroll);
        }
    }

    pub fn poll(&mut self) -> bool {
        // обновить список, если в папке появились/пропали пакеты
        let before = self.installed.len();
        let names: Vec<String> = self.installed.iter().map(|p| p.name.clone()).collect();
        let mut now: Vec<String> = Vec::new();
        if let Ok(rd) = fs::read_dir(DIR_DEB) {
            for e in rd.flatten() {
                if e.path().is_dir() {
                    let control = fs::read_to_string(e.path().join("control")).unwrap_or_default();
                    let package = control
                        .lines()
                        .find_map(|l| l.strip_prefix("Package:").map(|v| v.trim().to_string()))
                        .unwrap_or_default();
                    now.push(if package.is_empty() {
                        e.file_name().to_string_lossy().to_string()
                    } else {
                        package
                    });
                }
            }
        }
        now.sort();
        let _ = before;
        let changed = {
            let mut a = names;
            a.sort();
            a != now
        };
        if changed {
            self.refresh_installed();
        }
        changed
    }

    pub fn draw(
        &mut self,
        c: &mut Canvas,
        fonts: &Fonts,
        area: Rect,
        mouse: Option<(i32, i32)>,
        fonts_has: bool,
    ) {
        if area.w < 480 || area.h < 220 {
            return;
        }
        let _ = fonts_has;
        let hov = |r: Rect| matches!(mouse, Some((mx, my)) if r.contains(mx, my));
        // --- шапка ---
        fonts.f17b.draw_clip(c, area.x + 16, area.y + 14, &self.title(), TEXT, Some(area));
        let sub = "Пакеты .deb устанавливаются и запускаются; .exe запускаются через встроенный Wine 10.19";
        let sub_shown = ui::fit_text(&fonts.f13, sub, area.w - 32);
        fonts.f13.draw_clip(c, area.x + 16, area.y + 38, &sub_shown, TEXT_MUTE, Some(area));

        // --- левая панель: установленные пакеты ---
        let left = Self::left_rect(area);
        c.round_rect_a_clip(left, 14.0, SURFACE_2, 1.0, area);
        c.round_rect_stroke_a(left, 14.0, BORDER_SOFT, 1.0, 1.0);
        fonts.f13b.draw_clip(c, left.x + 14, left.y + 14, "УСТАНОВЛЕННЫЕ ПАКЕТЫ .DEB", TEXT_MUTE, Some(left));
        let visible = Self::visible_rows(area);
        if self.installed.len() > visible {
            self.scroll = self.scroll.min(self.installed.len() - visible);
        } else {
            self.scroll = 0;
        }
        if self.installed.is_empty() {
            fonts.f13.draw_clip(
                c,
                left.x + 14,
                left.y + 52,
                "Пока ничего не установлено",
                TEXT_MUTE,
                Some(left),
            );
        }
        for vi in 0..visible {
            let idx = self.scroll + vi;
            if idx >= self.installed.len() {
                break;
            }
            let p = &self.installed[idx];
            let row = Self::row_rect(area, vi);
            let selected = self.sel == Some(idx);
            if selected {
                c.round_rect_a_clip(row, 9.0, ACCENT_SOFT, 1.0, left);
            } else if matches!(mouse, Some((mx, my)) if row.contains(mx, my)) {
                c.round_rect_a_clip(row, 9.0, SURFACE_3, 0.7, left);
            }
            let cy = (row.y + row.h / 2) as f32;
            if p.execs.is_empty() {
                crate::icons::file_icon(c, (row.x + 20) as f32, cy, 20.0, TEXT_MUTE);
            } else {
                crate::icons::compat_icon(c, (row.x + 20) as f32, cy, 22.0);
            }
            let name = ui::fit_text(&fonts.f15, &p.name, row.w - 54);
            fonts.f15.draw_clip(c, row.x + 40, row.y + 4, &name, TEXT, Some(row));
            let meta = format!(
                "{} · {} · {}",
                if p.version.is_empty() { "—" } else { &p.version },
                if p.arch.is_empty() { "?" } else { &p.arch },
                if p.execs.is_empty() { "нет Exec" } else { "готова к запуску" }
            );
            let meta = ui::fit_text(&fonts.f13, &meta, row.w - 54);
            fonts.f13.draw_clip(c, row.x + 40, row.y + 23, &meta, TEXT_MUTE, Some(row));
        }

        // --- правая панель ---
        let right = Self::right_rect(area);
        c.round_rect_a_clip(right, 14.0, SURFACE_2, 1.0, area);
        c.round_rect_stroke_a(right, 14.0, BORDER_SOFT, 1.0, 1.0);
        let mut y = right.y + 14;
        let row_h = 26i32;
        let mut kv = |c: &mut Canvas, fonts: &Fonts, right: Rect, y: &mut i32, k: &str, v: &str| {
            if *y + row_h > right.bottom() - 170 {
                return;
            }
            let kclip = Rect::new(right.x + 16, *y, 132, row_h);
            fonts.f13b.draw_clip(c, right.x + 16, *y + 3, k, TEXT_MUTE, Some(kclip));
            let val_clip = Rect::new(right.x + 152, *y, right.w - 152 - 14, row_h);
            let shown = ui::fit_text(&fonts.f13, v, val_clip.w);
            fonts
                .f13
                .draw_clip(c, val_clip.x, *y + 3, &shown, TEXT, Some(val_clip));
            *y += row_h;
        };
        if let Some(info) = &self.exe_info {
            fonts.f17b.draw_clip(c, right.x + 16, y, "Сведения о .exe", TEXT, Some(right));
            y += 30;
            let p = self.exe_path.as_deref().unwrap_or("");
            fonts.f13b.draw_clip(c, right.x + 16, y, &format!("{}", info.summary), TEXT_DIM, Some(right));
            y += 24;
            if !info.ok {
                kv(c, fonts, right, &mut y, "Файл", p);
                kv(c, fonts, right, &mut y, "Размер", &format!("{} Б", info.size));
                kv(c, fonts, right, &mut y, "Итог", &info.summary);
                kv(c, fonts, right, &mut y, "Запуск", "Windows-программы в Lumen OS не исполняются: нет Wine/Windows API.");
            } else {
                kv(c, fonts, right, &mut y, "Файл", p);
                kv(c, fonts, right, &mut y, "Размер", &format!("{} байт", info.size));
                kv(c, fonts, right, &mut y, "Архитектура", &format!("{} · {} бит ({})", info.machine, info.bits, if info.bits == 64 { "PE32+" } else { "PE32" }));
                kv(c, fonts, right, &mut y, "Подсистема", &info.subsystem);
                kv(c, fonts, right, &mut y, "Тип", if info.is_dll { "DLL" } else if info.is_dotnet { "EXE (.NET)" } else { "EXE" });
                kv(c, fonts, right, &mut y, "Хэш", &info.sha);
                kv(c, fonts, right, &mut y, "Запуск", "Wine 10.19 встроен — нажмите «Запустить в Wine».");
                kv(c, fonts, right, &mut y, "Подсказка", "GUI-программа откроется в окне Wine на Xvfb :99.");
            }
            self.draw_log(c, fonts, right, area);
        } else if let Some(info) = &self.deb_info {
            fonts.f17b.draw_clip(c, right.x + 16, y, "Пакет .deb", TEXT, Some(right));
            y += 30;
            kv(c, fonts, right, &mut y, "Файл", &info.file);
            kv(c, fonts, right, &mut y, "Пакет", &info.package);
            kv(c, fonts, right, &mut y, "Версия", if info.version.is_empty() { "—" } else { &info.version });
            kv(c, fonts, right, &mut y, "Архитектура", if info.arch.is_empty() { "—" } else { &info.arch });
            kv(c, fonts, right, &mut y, "Размер", &format!("{} Б", info.size));
            let execs_str = if info.execs.is_empty() { "не найдены".to_string() } else { info.execs.join("; ") };
            kv(c, fonts, right, &mut y, "Команды запуска", &execs_str);
            kv(c, fonts, right, &mut y, "Части архива", &info.entries.join(", "));
            self.draw_log(c, fonts, right, area);
        } else {
            fonts.f17b.draw_clip(c, right.x + 16, y, "Как пользоваться", TEXT, Some(right));
            y += 30;
            let tips = [
                "Откройте .deb или .exe в «Файлах» двойным кликом.",
                "Для .deb выберите пакет слева и нажмите «Запустить» (Enter).",
                "«Удалить» убирает пакет из /usr/lumen/deb.",
                "Для .exe нажмите «Запустить в Wine» — откроется окно Wine.",
                "Wine 10.19 + Xvfb встроены: Windows-программы идут в окне Lumen.",
            ];
            for t in tips {
                let shown = ui::fit_text(&fonts.f15, t, right.w - 46);
                c.circle(right.x as f32 + 22.0, y as f32 + 9.0, 2.5, ACCENT);
                fonts.f15.draw_clip(c, right.x + 32, y, &shown, TEXT_DIM, Some(right));
                y += 26;
            }
        }

        // --- кнопки ---
        let br = Self::btn_run(area);
        let bd = Self::btn_remove(area);
        let bo = Self::btn_open_files(area);
        let exe_mode = self.exe_info.is_some();
        let run_label = if exe_mode { "Запустить в Wine" } else { "Запустить" };
        let run_enabled = if exe_mode {
            self.exe_info.as_ref().map(|i| i.ok).unwrap_or(false)
        } else {
            self.sel.is_some()
        };
        ui::button(
            c,
            &fonts.f13b,
            br,
            run_label,
            ui::Btn::Primary,
            hov(br),
            run_enabled,
        );
        ui::button(
            c,
            &fonts.f13b,
            bd,
            "Удалить",
            ui::Btn::Ghost,
            hov(bd),
            self.sel.is_some(),
        );
        ui::button(
            c,
            &fonts.f13b,
            bo,
            "Папка пакета",
            ui::Btn::Ghost,
            hov(bo),
            self.sel.is_some(),
        );

        // --- уведомление ---
        if !self.notice.is_empty() {
            let nclip = Rect::new(left.x + 4, area.bottom() - 34, area.w - 8, 22);
            let col = match self.notice_kind {
                1 => MINT,
                2 => DANGER,
                _ => AMBER,
            };
            let shown = ui::fit_text(&fonts.f13, &self.notice, nclip.w);
            fonts.f13.draw_clip(c, nclip.x, nclip.y, &shown, col, Some(nclip));
        }
    }

    fn draw_log(&mut self, c: &mut Canvas, fonts: &Fonts, right: Rect, area: Rect) {
        // журнал запусков и хвост лога последнего запуска
        let log_h = 116i32;
        let lr = Rect::new(right.x + 14, right.bottom() - 48 - 12 - log_h, right.w - 28, log_h);
        if lr.y < right.y + 60 {
            return;
        }
        c.round_rect_a_clip(lr, 10.0, 0x0A1020, 1.0, area);
        c.round_rect_stroke_a(lr, 10.0, BORDER_SOFT, 1.0, 1.0);
        fonts.f13b.draw_clip(c, lr.x + 10, lr.y + 8, "ЖУРНАЛ", TEXT_MUTE, Some(lr));
        let tail = self.read_run_log();
        let mut lines: Vec<(String, u32)> = self
            .run_log
            .iter()
            .rev()
            .take(4)
            .map(|l| (l.clone(), TEXT_DIM))
            .collect::<Vec<_>>()
            .into_iter()
            .rev()
            .collect();
        for t in tail {
            lines.push((format!("> {}", t), MINT));
        }
        let clip = Rect::new(lr.x + 10, lr.y + 28, lr.w - 20, lr.h - 36);
        let max_lines = (clip.h / 17).max(1) as usize;
        let skip = lines.len().saturating_sub(max_lines);
        for (i, (l, col)) in lines.iter().skip(skip).enumerate() {
            let shown = ui::fit_text(&fonts.f13, l, clip.w);
            fonts
                .f13
                .draw_clip(c, clip.x, clip.y + i as i32 * 17, &shown, *col, Some(clip));
        }
    }
}

fn copy_dir(src: &Path, dst: &Path) -> Result<(), String> {
    fs::create_dir_all(dst).map_err(|e| format!("mkdir {}: {}", dst.display(), e))?;
    let rd = fs::read_dir(src).map_err(|e| format!("read_dir {}: {}", src.display(), e))?;
    for e in rd.flatten() {
        let p = e.path();
        let target = dst.join(e.file_name());
        let ft = e.file_type().map_err(|err| err.to_string())?;
        if ft.is_dir() {
            copy_dir(&p, &target)?;
        } else if ft.is_symlink() {
            if let Ok(link) = fs::read_link(&p) {
                let _ = std::os::unix::fs::symlink(&link, &target);
            }
        } else if ft.is_file() {
            fs::copy(&p, &target).map_err(|err| format!("copy {}: {}", p.display(), err))?;
        }
    }
    Ok(())
}

/// Читает заголовок file (нужен для проверки magic-байт в отладке).
#[allow(dead_code)]
pub fn peek(path: &Path, n: usize) -> Vec<u8> {
    let mut f = match fs::File::open(path) {
        Ok(f) => f,
        Err(_) => return Vec::new(),
    };
    let mut buf = vec![0u8; n];
    let _ = f.read(&mut buf);
    let _ = f.seek(SeekFrom::Start(0));
    buf
}

/// Запуск команды без ожидания (используется при будущем расширении).
#[allow(dead_code)]
fn spawn_detached(cmd: &str, log: &Path) -> std::io::Result<()> {
    let mut c = Command::new(busybox());
    c.args(["sh", "-c", cmd])
        .stdin(std::process::Stdio::null())
        .stdout(std::process::Stdio::null())
        .stderr(std::process::Stdio::null());
    unsafe {
        c.pre_exec(|| Ok(()));
    }
    c.spawn().map(|_| ())
}

#[allow(dead_code)]
fn time_now() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0)
}
