//! Формат .LOEF (Lumen OS Executable File) — собственный исполняемый формат Lumen OS.
//!
//! Файл состоит из 64-байтного заголовка (little-endian), текстового манифеста
//! (key=value, UTF-8) и полезной нагрузки — статического ELF64 x86_64 (musl).
//!
//! Заголовок:
//!   0..4   "LOEF"            сигнатура
//!   4..6   u16 version        версия формата (1)
//!   6..8   u16 flags          бит 0 — ELF64 x86_64
//!   8..12  u32 manifest_off   смещение манифеста от начала файла
//!  12..16  u32 manifest_len   длина манифеста
//!  16..20  u32 payload_off    смещение полезной нагрузки
//!  20..24  u32 payload_len    длина полезной нагрузки
//!  24..28  u32 manifest_crc32 CRC-32 (IEEE) манифеста
//!  28..60  sha256[32]         SHA-256 полезной нагрузки
//!  60..64  u32 header_crc32   CRC-32 байтов 0..60 заголовка
//!
//! Манифест — строки `ключ=значение`: name, version, description, author.

use std::fs;
use std::os::unix::fs::PermissionsExt;
use std::path::Path;
use std::process::{Command, Stdio};

use crate::klog;

pub const LOEF_VERSION: u16 = 1;
pub const LOEF_FLAG_ELF64: u16 = 1;
pub const LOEF_HEADER_LEN: usize = 64;
pub const LOEF_MAX_FILE: usize = 80 * 1024 * 1024;
pub const LOEF_MAX_MANIFEST: usize = 16 * 1024;

#[derive(Clone, Debug)]
pub struct LoefInfo {
    pub name: String,
    pub version: String,
    pub description: String,
    pub author: String,
    pub payload_len: usize,
    pub sha256: String,
}

pub fn is_loef(path: &Path) -> bool {
    path.extension()
        .map(|e| e.eq_ignore_ascii_case("loef"))
        .unwrap_or(false)
}

fn crc32(data: &[u8]) -> u32 {
    let mut crc: u32 = 0xFFFF_FFFF;
    for &b in data {
        crc ^= b as u32;
        for _ in 0..8 {
            crc = if crc & 1 != 0 {
                (crc >> 1) ^ 0xEDB8_8320
            } else {
                crc >> 1
            };
        }
    }
    !crc
}

/// SHA-256 (FIPS 180-4) — без внешних зависимостей.
fn sha256(data: &[u8]) -> [u8; 32] {
    const K: [u32; 64] = [
        0x428a2f98, 0x71374491, 0xb5c0fbcf, 0xe9b5dba5, 0x3956c25b, 0x59f111f1, 0x923f82a4,
        0xab1c5ed5, 0xd807aa98, 0x12835b01, 0x243185be, 0x550c7dc3, 0x72be5d74, 0x80deb1fe,
        0x9bdc06a7, 0xc19bf174, 0xe49b69c1, 0xefbe4786, 0x0fc19dc6, 0x240ca1cc, 0x2de92c6f,
        0x4a7484aa, 0x5cb0a9dc, 0x76f988da, 0x983e5152, 0xa831c66d, 0xb00327c8, 0xbf597fc7,
        0xc6e00bf3, 0xd5a79147, 0x06ca6351, 0x14292967, 0x27b70a85, 0x2e1b2138, 0x4d2c6dfc,
        0x53380d13, 0x650a7354, 0x766a0abb, 0x81c2c92e, 0x92722c85, 0xa2bfe8a1, 0xa81a664b,
        0xc24b8b70, 0xc76c51a3, 0xd192e819, 0xd6990624, 0xf40e3585, 0x106aa070, 0x19a4c116,
        0x1e376c08, 0x2748774c, 0x34b0bcb5, 0x391c0cb3, 0x4ed8aa4a, 0x5b9cca4f, 0x682e6ff3,
        0x748f82ee, 0x78a5636f, 0x84c87814, 0x8cc70208, 0x90befffa, 0xa4506ceb, 0xbef9a3f7,
        0xc67178f2,
    ];
    let mut h: [u32; 8] = [
        0x6a09e667, 0xbb67ae85, 0x3c6ef372, 0xa54ff53a, 0x510e527f, 0x9b05688c, 0x1f83d9ab,
        0x5be0cd19,
    ];
    let bit_len = (data.len() as u64).wrapping_mul(8);
    let mut msg = data.to_vec();
    msg.push(0x80);
    while msg.len() % 64 != 56 {
        msg.push(0);
    }
    msg.extend_from_slice(&bit_len.to_be_bytes());
    let mut w = [0u32; 64];
    for chunk in msg.chunks_exact(64) {
        for i in 0..16 {
            w[i] = u32::from_be_bytes([
                chunk[i * 4],
                chunk[i * 4 + 1],
                chunk[i * 4 + 2],
                chunk[i * 4 + 3],
            ]);
        }
        for i in 16..64 {
            let s0 = w[i - 15].rotate_right(7) ^ w[i - 15].rotate_right(18) ^ (w[i - 15] >> 3);
            let s1 = w[i - 2].rotate_right(17) ^ w[i - 2].rotate_right(19) ^ (w[i - 2] >> 10);
            w[i] = w[i - 16]
                .wrapping_add(s0)
                .wrapping_add(w[i - 7])
                .wrapping_add(s1);
        }
        let (mut a, mut b, mut c, mut d, mut e, mut f, mut g, mut hh) =
            (h[0], h[1], h[2], h[3], h[4], h[5], h[6], h[7]);
        for i in 0..64 {
            let s1 = e.rotate_right(6) ^ e.rotate_right(11) ^ e.rotate_right(25);
            let ch = (e & f) ^ ((!e) & g);
            let t1 = hh
                .wrapping_add(s1)
                .wrapping_add(ch)
                .wrapping_add(K[i])
                .wrapping_add(w[i]);
            let s0 = a.rotate_right(2) ^ a.rotate_right(13) ^ a.rotate_right(22);
            let maj = (a & b) ^ (a & c) ^ (b & c);
            let t2 = s0.wrapping_add(maj);
            hh = g;
            g = f;
            f = e;
            e = d.wrapping_add(t1);
            d = c;
            c = b;
            b = a;
            a = t1.wrapping_add(t2);
        }
        h[0] = h[0].wrapping_add(a);
        h[1] = h[1].wrapping_add(b);
        h[2] = h[2].wrapping_add(c);
        h[3] = h[3].wrapping_add(d);
        h[4] = h[4].wrapping_add(e);
        h[5] = h[5].wrapping_add(f);
        h[6] = h[6].wrapping_add(g);
        h[7] = h[7].wrapping_add(hh);
    }
    let mut out = [0u8; 32];
    for i in 0..8 {
        out[i * 4..i * 4 + 4].copy_from_slice(&h[i].to_be_bytes());
    }
    out
}

fn hex(bytes: &[u8]) -> String {
    let mut s = String::with_capacity(bytes.len() * 2);
    for b in bytes {
        s.push_str(&format!("{:02x}", b));
    }
    s
}

fn parse_manifest(text: &str) -> Vec<(String, String)> {
    let mut out = Vec::new();
    for line in text.lines() {
        let l = line.trim();
        if l.is_empty() || l.starts_with('#') {
            continue;
        }
        if let Some((k, v)) = l.split_once('=') {
            out.push((k.trim().to_string(), v.trim().to_string()));
        }
    }
    out
}

fn get(m: &[(String, String)], key: &str) -> String {
    m.iter()
        .find(|(k, _)| k == key)
        .map(|(_, v)| v.clone())
        .unwrap_or_default()
}

fn check_elf64(payload: &[u8]) -> Result<(), String> {
    if payload.len() < 64 {
        return Err("полезная нагрузка слишком короткая для ELF".to_string());
    }
    if &payload[0..4] != b"\x7fELF" {
        return Err("полезная нагрузка не является ELF-файлом".to_string());
    }
    if payload[4] != 2 || payload[5] != 1 {
        return Err("нужен 64-битный little-endian ELF".to_string());
    }
    let e_type = u16::from_le_bytes([payload[16], payload[17]]);
    let e_machine = u16::from_le_bytes([payload[18], payload[19]]);
    if e_type != 2 && e_type != 3 {
        return Err(format!("ELF не исполняемый (тип {})", e_type));
    }
    if e_machine != 62 {
        return Err(format!("ELF не для x86_64 (machine {})", e_machine));
    }
    Ok(())
}

/// Проверяет файл LOEF целиком и возвращает сведения о нём и границы нагрузки.
fn validate(data: &[u8]) -> Result<(LoefInfo, usize, usize), String> {
    if data.len() < LOEF_HEADER_LEN {
        return Err("файл короче заголовка LOEF".to_string());
    }
    if &data[0..4] != b"LOEF" {
        return Err("неверная сигнатура (ожидается LOEF)".to_string());
    }
    let u16_at = |o: usize| u16::from_le_bytes([data[o], data[o + 1]]);
    let u32_at = |o: usize| u32::from_le_bytes([data[o], data[o + 1], data[o + 2], data[o + 3]]);
    let version = u16_at(4);
    let flags = u16_at(6);
    if version != LOEF_VERSION {
        return Err(format!("неподдерживаемая версия LOEF: {}", version));
    }
    if flags & LOEF_FLAG_ELF64 == 0 {
        return Err("неизвестный тип полезной нагрузки".to_string());
    }
    let hdr_crc = u32_at(60);
    if crc32(&data[0..60]) != hdr_crc {
        return Err("повреждён заголовок (CRC-32 не совпадает)".to_string());
    }
    let m_off = u32_at(8) as usize;
    let m_len = u32_at(12) as usize;
    let p_off = u32_at(16) as usize;
    let p_len = u32_at(20) as usize;
    let m_crc = u32_at(24);
    if m_len == 0 || m_len > LOEF_MAX_MANIFEST || m_off < LOEF_HEADER_LEN {
        return Err("некорректные границы манифеста".to_string());
    }
    if p_len < 64 || p_len > LOEF_MAX_FILE || p_off < m_off + m_len {
        return Err("некорректные границы полезной нагрузки".to_string());
    }
    if p_off.checked_add(p_len).map(|e| e > data.len()).unwrap_or(true) {
        return Err("файл обрезан (нагрузка выходит за конец файла)".to_string());
    }
    let manifest_bytes = &data[m_off..m_off + m_len];
    if crc32(manifest_bytes) != m_crc {
        return Err("повреждён манифест (CRC-32 не совпадает)".to_string());
    }
    let manifest_text = std::str::from_utf8(manifest_bytes)
        .map_err(|_| "манифест не в кодировке UTF-8".to_string())?;
    let manifest = parse_manifest(manifest_text);
    let payload = &data[p_off..p_off + p_len];
    let digest = sha256(payload);
    let stored = &data[28..60];
    if digest != stored {
        return Err(format!(
            "контрольная сумма SHA-256 не совпадает (ожидалось {}, получено {})",
            hex(stored),
            hex(&digest)
        ));
    }
    check_elf64(payload)?;
    let mut name = get(&manifest, "name");
    if name.is_empty() {
        name = "Lumen OS Executable".to_string();
    }
    let info = LoefInfo {
        name,
        version: {
            let v = get(&manifest, "version");
            if v.is_empty() { "1.0".to_string() } else { v }
        },
        description: get(&manifest, "description"),
        author: get(&manifest, "author"),
        payload_len: p_len,
        sha256: hex(&digest),
    };
    Ok((info, p_off, p_len))
}

/// Читает и проверяет .LOEF, возвращает сведения для интерфейса.
pub fn inspect(path: &Path) -> Result<LoefInfo, String> {
    let meta = fs::metadata(path).map_err(|e| format!("файл недоступен: {}", e))?;
    if meta.len() as usize > LOEF_MAX_FILE {
        return Err(format!("файл слишком большой ({} байт)", meta.len()));
    }
    let data = fs::read(path).map_err(|e| format!("чтение: {}", e))?;
    validate(&data).map(|(i, _, _)| i)
}

fn sanitize_stem(s: &str) -> String {
    let mut out = String::new();
    for ch in s.chars() {
        if ch.is_ascii_alphanumeric() || ch == '_' || ch == '-' || ch == '.' {
            out.push(ch);
        } else {
            out.push('_');
        }
    }
    let t = out.trim_matches('_').to_string();
    if t.is_empty() { "app".to_string() } else { t }
}

/// Запускает .LOEF: проверяет контейнер, извлекает ELF во временный каталог,
/// запускает процесс (он рисует напрямую в /dev/fb0) и ждёт завершения.
pub fn run(path: &str) -> Result<(), String> {
    let p = Path::new(path);
    let meta = fs::metadata(p).map_err(|e| format!("файл недоступен: {}", e))?;
    if meta.len() as usize > LOEF_MAX_FILE {
        return Err(format!("файл слишком большой ({} байт)", meta.len()));
    }
    let data = fs::read(p).map_err(|e| format!("чтение: {}", e))?;
    let (info, p_off, p_len) = validate(&data)?;
    klog(&format!(
        "loef: запуск «{}» {} ({} байт, sha256 {}…)",
        info.name,
        info.version,
        p_len,
        &info.sha256[..12.min(info.sha256.len())]
    ));
    let stem = p
        .file_stem()
        .map(|s| sanitize_stem(&s.to_string_lossy()))
        .unwrap_or_else(|| "app".to_string());
    let dir = format!("/tmp/loef-run-{}", std::process::id());
    let _ = fs::remove_dir_all(&dir);
    fs::create_dir_all(&dir).map_err(|e| format!("каталог {}: {}", dir, e))?;
    let exe_path = format!("{}/{}.bin", dir, stem);
    fs::write(&exe_path, &data[p_off..p_off + p_len])
        .map_err(|e| format!("запись нагрузки {}: {}", exe_path, e))?;
    fs::set_permissions(&exe_path, fs::Permissions::from_mode(0o755))
        .map_err(|e| format!("права {}: {}", exe_path, e))?;
    let output = Command::new(&exe_path)
        .env("HOME", "/home/user")
        .env("USER", "user")
        .env("LOGNAME", "user")
        .env("PATH", "/usr/local/bin:/usr/bin:/bin")
        .env("TERM", "linux")
        .env("LOEF_FILE", path)
        .env("LOEF_NAME", &info.name)
        .env("LOEF_VERSION", &info.version)
        .stdin(Stdio::null())
        .output();
    let _ = fs::remove_dir_all(&dir);
    match output {
        Ok(o) => {
            let stderr = String::from_utf8_lossy(&o.stderr);
            let stdout = String::from_utf8_lossy(&o.stdout);
            for line in stderr.lines().filter(|l| !l.trim().is_empty()).take(40) {
                klog(&format!("loef[{}]: {}", info.name, line));
            }
            if o.status.success() {
                klog(&format!("loef: «{}» завершился: {}", info.name, o.status));
                Ok(())
            } else {
                // Программа не смогла нормально отработать (например, игра не
                // открыла /dev/fb0 или упала): показываем причину пользователю.
                let last = stderr
                    .lines()
                    .rev()
                    .find(|l| !l.trim().is_empty())
                    .or_else(|| stdout.lines().rev().find(|l| !l.trim().is_empty()))
                    .map(|l| l.trim().to_string())
                    .unwrap_or_else(|| "программа ничего не вывела".to_string());
                let code = o
                    .status
                    .code()
                    .map(|c| c.to_string())
                    .unwrap_or_else(|| "сигнал".to_string());
                Err(format!(
                    "«{}» завершилась с ошибкой (код {}): {}",
                    info.name, code, last
                ))
            }
        }
        Err(e) => Err(format!("не удалось запустить {}: {}", exe_path, e)),
    }
}
