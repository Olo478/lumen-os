//! Синхронизация системных часов. На ноутбуках со сбитыми часами RTC (севшая
//! батарейка CMOS и т. п.) время может отставать от даты выпуска HTTPS-сертификатов:
//! curl/OpenSSL тогда падает с «certificate is not yet valid (9)» (код 60) или
//! «certificate has expired (10)». Синхронизируем часы по NTP (busybox ntpd),
//! запасной путь — заголовок Date от HTTP-сервера (если UDP/123 недоступен).

use std::process::{Command, Stdio};
use std::time::{SystemTime, UNIX_EPOCH};

const BUSYBOX: &str = "/bin/busybox";
const CURL: &str = "/usr/bin/curl";
const PATH_ENV: &str = "/usr/local/bin:/usr/bin:/bin:/sbin:/usr/sbin";
/// 1 января 2026 00:00 UTC. Если часы раньше — они явно сбиты: действующие
/// сертификаты выпущены позже, HTTPS будет падать с «not yet valid».
const MIN_VALID_EPOCH: i64 = 1_767_225_600;

pub fn now_epoch() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs() as i64)
        .unwrap_or(0)
}

/// Часы явно отстают (раньше 2026 года)?
pub fn clock_behind() -> bool {
    now_epoch() < MIN_VALID_EPOCH
}

fn fmt_utc(epoch: i64) -> String {
    let days = epoch.div_euclid(86400);
    let (y, m, d) = crate::clock::civil_from_days(days);
    let s = epoch.rem_euclid(86400);
    format!(
        "{:04}-{:02}-{:02} {:02}:{:02}:{:02}",
        y,
        m,
        d,
        s / 3600,
        (s % 3600) / 60,
        s % 60
    )
}

/// Дни от 1970-01-01 -> дата (обратное к clock::civil_from_days).
fn days_from_civil(y: i64, m: u32, d: u32) -> i64 {
    let y = if m <= 2 { y - 1 } else { y };
    let era = if y >= 0 { y } else { y - 399 } / 400;
    let yoe = y - era * 400;
    let mp = (m as i64 + 9) % 12;
    let doy = (153 * mp + 2) / 5 + d as i64 - 1;
    let doe = yoe * 365 + yoe / 4 - yoe / 100 + doy;
    era * 146097 + doe - 719468
}

/// Разбирает заголовок Date в формате IMF-fixdate: «Thu, 31 Dec 2026 13:00:00 GMT».
fn parse_http_date(s: &str) -> Option<i64> {
    let s = s.trim();
    let rest = match s.split_once(',') {
        Some((_, r)) => r.trim(),
        None => s,
    };
    let parts: Vec<&str> = rest.split_whitespace().collect();
    if parts.len() < 5 {
        return None;
    }
    let d: u32 = parts[0].parse().ok()?;
    let mon = match parts[1].to_ascii_lowercase().as_str() {
        "jan" => 1u32,
        "feb" => 2,
        "mar" => 3,
        "apr" => 4,
        "may" => 5,
        "jun" => 6,
        "jul" => 7,
        "aug" => 8,
        "sep" => 9,
        "oct" => 10,
        "nov" => 11,
        "dec" => 12,
        _ => return None,
    };
    let y: i64 = parts[2].parse().ok()?;
    let hm: Vec<&str> = parts[3].split(':').collect();
    if hm.len() < 3 {
        return None;
    }
    let hh: i64 = hm[0].parse().ok()?;
    let mm: i64 = hm[1].parse().ok()?;
    let ss: i64 = hm[2].parse().ok()?;
    if !(1..=31).contains(&d) || !(0..24).contains(&hh) || !(0..60).contains(&mm) {
        return None;
    }
    Some(days_from_civil(y, mon, d) * 86400 + hh * 3600 + mm * 60 + ss)
}

fn set_time_utc(epoch: i64) -> bool {
    let s = fmt_utc(epoch);
    let st = Command::new(BUSYBOX)
        .args(["date", "-u", "-s", &s])
        .env("PATH", PATH_ENV)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .status();
    matches!(st, Ok(x) if x.success())
}

/// NTP через busybox: `ntpd -q -n -p PEER...` — не демонизируется (-n) и
/// выходит после первой установки времени (-q).
fn ntp_sync() -> bool {
    let st = Command::new(BUSYBOX)
        .args([
            "timeout",
            "8",
            BUSYBOX,
            "ntpd",
            "-q",
            "-n",
            "-p",
            "0.pool.ntp.org",
            "-p",
            "1.pool.ntp.org",
            "-p",
            "2.pool.ntp.org",
            "-p",
            "3.pool.ntp.org",
        ])
        .env("PATH", PATH_ENV)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .status();
    matches!(st, Ok(x) if x.success()) && now_epoch() >= MIN_VALID_EPOCH
}

/// Запасной путь: HEAD-запрос по обычному HTTP (без TLS) и разбор заголовка
/// Date. Сначала пробуем тот же хост, к которому был HTTPS-запрос (url_hint).
fn http_date_sync(url_hint: Option<&str>) -> bool {
    let mut urls: Vec<String> = Vec::new();
    if let Some(h) = url_hint {
        let h = h.trim();
        if let Some(rest) = h.strip_prefix("https://") {
            urls.push(format!("http://{}", rest));
        } else if h.starts_with("http://") {
            urls.push(h.to_string());
        }
    }
    for u in ["http://github.com/", "http://example.com/", "http://ya.ru/"] {
        urls.push(u.to_string());
    }
    for u in urls {
        let out = Command::new(CURL)
            .args([
                "-sI",
                "--max-time",
                "6",
                "--proto",
                "=http",
                "-A",
                "LumenOS-timesync/1.0",
                &u,
            ])
            .env("PATH", PATH_ENV)
            .env("HOME", "/home/user")
            .stdin(Stdio::null())
            .output();
        let Ok(o) = out else { continue };
        let text = String::from_utf8_lossy(&o.stdout);
        for line in text.lines() {
            let t = line.trim();
            if let Some(head) = t.get(..5) {
                if head.eq_ignore_ascii_case("date:") {
                    if let Some(ep) = parse_http_date(&t[5..]) {
                        // Берём только «разумное» время (после 2026 года): чужой
                        // или подменённый Date не должен уводить часы в прошлое.
                        if ep >= MIN_VALID_EPOCH && set_time_utc(ep) && !clock_behind() {
                            return true;
                        }
                    }
                }
            }
        }
    }
    false
}

/// Пытается исправить системные часы. `force = false` — только если часы явно
/// отстают (раньше 2026 года); `force = true` — при ошибке TLS, даже если дата
/// выглядит правдоподобно (сертификат мог быть выпущен позже). `url_hint` —
/// адрес, запрос к которому упал: по тому же хосту делаем HTTP-запрос за Date.
pub fn sync(force: bool, url_hint: Option<&str>) -> bool {
    if !force && !clock_behind() {
        return false;
    }
    let before = now_epoch();
    // Только klog: println! паникует при ошибке записи в stdout, а на ноутбуке
    // stdout — консоль tty0 (fbcon), и запись оттуда может не пройти; паника в
    // потоке загрузки браузера давала «Поток загрузки завершился неожиданно».
    crate::klog(&format!(
        "timesync: часы {} — синхронизация (NTP)",
        fmt_utc(before)
    ));
    if ntp_sync() {
        crate::klog(&format!(
            "timesync: часы установлены {} (NTP)",
            fmt_utc(now_epoch())
        ));
        return true;
    }
    if http_date_sync(url_hint) {
        crate::klog(&format!(
            "timesync: часы установлены {} (Date по HTTP; было {})",
            fmt_utc(now_epoch()),
            fmt_utc(before)
        ));
        return true;
    }
    crate::klog(&format!(
        "timesync: не удалось синхронизировать часы (было {})",
        fmt_utc(before)
    ));
    false
}
