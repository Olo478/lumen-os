//! Сетевые операции Lumen OS: состояние интерфейсов, DHCP/статика (busybox),
//! а также Wi‑Fi через iw/wpa_supplicant.

use std::fs;
use std::net::Ipv4Addr;
use std::path::Path;
use std::process::{Command, Stdio};
use std::time::{Duration, Instant};

const PATH_ENV: &str = "/usr/local/bin:/usr/bin:/bin:/sbin:/usr/sbin";
const BUSYBOX: &str = "/bin/busybox";
const IW: &str = "/usr/sbin/iw";
const WPA_SUPPLICANT: &str = "/sbin/wpa_supplicant";
const WPA_CLI: &str = "/sbin/wpa_cli";
const WPA_CTRL_DIR: &str = "/tmp/wpa_supplicant";
const UDHCPC_SCRIPT: &str = "/usr/share/udhcpc/default.script";

#[derive(Clone)]
pub struct Iface {
    pub name: String,
    pub mac: String,
    /// "192.168.1.10/24" или пусто
    pub ip: String,
    pub ip_only: String,
    /// "255.255.255.0" или пусто
    pub mask: String,
    pub gw: String,
    /// operstate: up/down/unknown/...
    pub state: String,
    pub carrier: bool,
    pub wireless: bool,
}

#[derive(Clone)]
pub struct WifiNet {
    pub ssid: String,
    pub signal: i32,
    pub secured: bool,
}

pub fn iface_names() -> Vec<String> {
    let mut v: Vec<String> = Vec::new();
    if let Ok(rd) = fs::read_dir("/sys/class/net") {
        for e in rd.flatten() {
            let n = e.file_name().to_string_lossy().to_string();
            if n != "lo" {
                v.push(n);
            }
        }
    }
    v.sort();
    v
}

pub fn is_wireless(name: &str) -> bool {
    Path::new(&format!("/sys/class/net/{}/wireless", name)).exists()
        || Path::new(&format!("/sys/class/net/{}/phy80211", name)).exists()
}

fn read_trim(path: &str) -> String {
    fs::read_to_string(path)
        .map(|s| s.trim().to_string())
        .unwrap_or_default()
}

fn tail_line(s: &str) -> String {
    s.lines()
        .map(|l| l.trim())
        .filter(|l| !l.is_empty())
        .last()
        .unwrap_or("нет ответа")
        .to_string()
}

fn run(args: &[&str]) -> (bool, String) {
    match Command::new(BUSYBOX)
        .args(args)
        .env("PATH", PATH_ENV)
        .output()
    {
        Ok(o) => {
            let mut s = String::from_utf8_lossy(&o.stdout).to_string();
            if !o.stderr.is_empty() {
                if !s.is_empty() && !s.ends_with('\n') {
                    s.push('\n');
                }
                s.push_str(&String::from_utf8_lossy(&o.stderr));
            }
            (o.status.success(), s)
        }
        Err(e) => (false, e.to_string()),
    }
}

pub fn prefix_to_mask(p: u32) -> String {
    if p == 0 {
        return "0.0.0.0".to_string();
    }
    let bits: u32 = if p >= 32 {
        0xFFFF_FFFF
    } else {
        0xFFFF_FFFFu32 << (32 - p)
    };
    let b = bits.to_be_bytes();
    format!("{}.{}.{}.{}", b[0], b[1], b[2], b[3])
}

pub fn mask_to_prefix(mask: &str) -> Option<u32> {
    let ip: Ipv4Addr = mask.trim().parse().ok()?;
    let bits = u32::from(ip);
    let ones = bits.leading_ones();
    let expect = if ones >= 32 {
        u32::MAX
    } else if ones == 0 {
        0
    } else {
        u32::MAX << (32 - ones)
    };
    if bits == expect {
        Some(ones)
    } else {
        None
    }
}

pub fn is_valid_ipv4(s: &str) -> bool {
    s.trim().parse::<Ipv4Addr>().is_ok()
}

pub fn normalize_mask(s: &str) -> Option<String> {
    let t = s.trim();
    if t.is_empty() {
        return None;
    }
    if let Ok(p) = t.parse::<u32>() {
        if (1..=32).contains(&p) {
            return Some(prefix_to_mask(p));
        }
        return None;
    }
    if mask_to_prefix(t).is_some() {
        return Some(t.to_string());
    }
    None
}

pub fn parse_dns(s: &str) -> Result<Vec<String>, String> {
    let mut out = Vec::new();
    for tok in s.split(|c| c == ',' || c == ';' || c == ' ') {
        let t = tok.trim();
        if t.is_empty() {
            continue;
        }
        if t.parse::<Ipv4Addr>().is_err() {
            return Err(format!("неверный адрес DNS: {}", t));
        }
        out.push(t.to_string());
    }
    Ok(out)
}

pub fn read_dns() -> String {
    let mut out: Vec<String> = Vec::new();
    if let Ok(s) = fs::read_to_string("/etc/resolv.conf") {
        for line in s.lines() {
            let t = line.trim();
            if let Some(rest) = t.strip_prefix("nameserver") {
                let ip = rest.trim();
                if !ip.is_empty() && !out.iter().any(|x| x == ip) {
                    out.push(ip.to_string());
                }
            }
        }
    }
    out.join(", ")
}

fn parse_ipv4(name: &str) -> (String, String) {
    let (ok, out) = run(&["ip", "-4", "-o", "addr", "show", "dev", name]);
    if !ok {
        return (String::new(), String::new());
    }
    for line in out.lines() {
        let mut it = line.split_whitespace();
        while let Some(tok) = it.next() {
            if tok == "inet" {
                if let Some(addr) = it.next() {
                    let addr = addr.trim();
                    if let Some((ip, plen)) = addr.split_once('/') {
                        let p: u32 = plen.parse().unwrap_or(24);
                        let _ = ip;
                        return (addr.to_string(), prefix_to_mask(p));
                    }
                    return (addr.to_string(), String::new());
                }
            }
        }
    }
    (String::new(), String::new())
}

fn read_gw(name: &str) -> String {
    if let Ok(s) = fs::read_to_string("/proc/net/route") {
        for line in s.lines().skip(1) {
            let f: Vec<&str> = line.split_whitespace().collect();
            if f.len() >= 8 && f[0] == name && f[1] == "00000000" && f[7] == "00000000" {
                if let Ok(v) = u32::from_str_radix(f[2], 16) {
                    let b = v.to_le_bytes();
                    return format!("{}.{}.{}.{}", b[0], b[1], b[2], b[3]);
                }
            }
        }
    }
    String::new()
}

pub fn read_iface(name: &str) -> Iface {
    let mac = read_trim(&format!("/sys/class/net/{}/address", name));
    let wireless = is_wireless(name);
    let state = read_trim(&format!("/sys/class/net/{}/operstate", name));
    let carrier = read_trim(&format!("/sys/class/net/{}/carrier", name)) == "1";
    let (ip, mask) = parse_ipv4(name);
    let ip_only = ip.split('/').next().unwrap_or("").to_string();
    let gw = read_gw(name);
    Iface {
        name: name.to_string(),
        mac,
        ip,
        ip_only,
        mask,
        gw,
        state,
        carrier,
        wireless,
    }
}

pub fn snapshot() -> Vec<Iface> {
    iface_names().iter().map(|n| read_iface(n)).collect()
}

pub fn run_udhcpc(name: &str) -> (bool, String) {
    run(&[
        "udhcpc",
        "-i",
        name,
        "-n",
        "-q",
        "-t",
        "6",
        "-T",
        "2",
        "-s",
        UDHCPC_SCRIPT,
    ])
}

pub fn apply_dhcp(name: &str) -> (bool, String) {
    let _ = run(&["ifconfig", name, "up"]);
    let (ok, out) = run_udhcpc(name);
    if ok {
        let iface = read_iface(name);
        if iface.ip.is_empty() {
            (
                false,
                format!("DHCP завершился, но адрес не назначен: {}", tail_line(&out)),
            )
        } else {
            (true, format!("DHCP: {} получил {}", name, iface.ip))
        }
    } else {
        (
            false,
            format!(
                "DHCP не ответил: {} (в VMware проверьте службу VMnetDHCP на хосте)",
                tail_line(&out)
            ),
        )
    }
}

/// Проверка ICMP-доступности адреса через busybox ping (1 пакет, ожидание 2 с).
/// Используется как вспомогательный шаг, чтобы ядро выполнило ARP-запрос шлюза.
pub fn ping_host(host: &str) -> bool {
    let host = host.trim();
    if host.is_empty() {
        return false;
    }
    run(&["ping", "-c", "1", "-W", "2", host]).0
}

/// Есть ли в ARP-таблице запись для IPv4-адреса (L2-доступность шлюза).
fn arp_has(ip: &str) -> bool {
    if let Ok(s) = fs::read_to_string("/proc/net/arp") {
        for line in s.lines().skip(1) {
            let cols: Vec<&str> = line.split_whitespace().collect();
            if cols.len() >= 4
                && cols[0] == ip
                && cols[2] != "0x0"
                && cols[3] != "00:00:00:00:00:00"
            {
                return true;
            }
        }
    }
    false
}

/// Ошибка HTTP(S)-проверки: код выхода curl и текст ошибки.
struct HttpFail {
    code: i32,
    text: String,
}

/// Похожа ли ошибка на проблему с DNS (имя не разрешается).
fn is_dns_fail(f: &HttpFail) -> bool {
    f.code == 6
        || f.text.contains("Could not resolve")
        || f.text.contains("Resolving timed out")
}

/// HTTP(S)-проверка: curl запрашивает URL и возвращает HTTP-код ответа.
/// При ошибке TLS/сертификата (сбиты часы) синхронизирует время и повторяет запрос.
fn http_check(url: &str) -> Result<u16, HttpFail> {
    let agent = "LumenOS-netcheck/1.0";
    let run_curl = || {
        Command::new("/usr/bin/curl")
            .args([
                "-sS",
                "-L",
                "--max-time",
                "8",
                "--connect-timeout",
                "4",
                "--proto",
                "=http,https",
                "-A",
                agent,
                "-o",
                "/dev/null",
                "-w",
                "%{http_code}",
                url,
            ])
            .env("PATH", PATH_ENV)
            .env("HOME", "/home/user")
            .output()
    };
    let mut out = run_curl();
    if let Ok(o) = &out {
        if !o.status.success() && matches!(o.status.code(), Some(35) | Some(60)) {
            if crate::timesync::sync(true, Some(url)) {
                out = run_curl();
            }
        }
    }
    match out {
        Ok(o) => {
            let code_txt = String::from_utf8_lossy(&o.stdout).trim().to_string();
            let code: u16 = code_txt.parse().unwrap_or(0);
            if code > 0 {
                Ok(code)
            } else {
                let rc = o.status.code().unwrap_or(-1);
                let err = String::from_utf8_lossy(&o.stderr).trim().to_string();
                let first = err.lines().next().unwrap_or("").trim().to_string();
                let text = if first.is_empty() {
                    format!("curl: код выхода {}", rc)
                } else {
                    first
                };
                Err(HttpFail { code: rc, text })
            }
        }
        Err(e) => Err(HttpFail {
            code: -1,
            text: format!("curl не запустился: {}", e),
        }),
    }
}

/// Прописывает в начало /etc/resolv.conf запасные DNS-серверы (Яндекс.DNS 77.88.8.8
/// и 77.88.8.1, Google 8.8.8.8), сохраняя прежние серверы после них.
fn set_dns_fallback() -> bool {
    const FALLBACK: [&str; 3] = ["77.88.8.8", "77.88.8.1", "8.8.8.8"];
    let cur = fs::read_to_string("/etc/resolv.conf").unwrap_or_default();
    let mut lines: Vec<String> = FALLBACK
        .iter()
        .map(|ip| format!("nameserver {}", ip))
        .collect();
    for l in cur.lines() {
        let t = l.trim();
        if t.is_empty() || t.starts_with('#') {
            continue;
        }
        if FALLBACK.iter().any(|ip| t == format!("nameserver {}", ip)) {
            continue;
        }
        lines.push(t.to_string());
    }
    let new = lines.join("\n") + "\n";
    if new == cur {
        return false;
    }
    if fs::write("/etc/resolv.conf", &new).is_ok() {
        crate::klog(
            "net: DNS шлюза не отвечает — в /etc/resolv.conf прописаны запасные DNS 77.88.8.8, 77.88.8.1, 8.8.8.8",
        );
        true
    } else {
        false
    }
}

fn short_fail(t: &str) -> String {
    let t = t.trim_start_matches("curl: ");
    let s: String = t.chars().take(110).collect();
    if s.len() < t.len() {
        format!("{}…", s)
    } else {
        s
    }
}

/// Проверка связи: шлюз (ARP-запись в /proc/net/arp, ICMP не обязателен) и
/// интернет (HTTP-запрос к каналу обновлений Lumen OS, запасной адрес — ya.ru).
/// Если оба адреса не разрешаются, пробует запасные DNS и повторяет проверку.
pub fn check_internet(gw: &str) -> (bool, String) {
    let mut s = String::new();
    let gw = gw.trim();
    if !gw.is_empty() {
        let gw_ok = arp_has(gw) || {
            let _ = ping_host(gw);
            arp_has(gw)
        };
        s.push_str(&format!(
            "шлюз {} — {}; ",
            gw,
            if gw_ok { "доступен" } else { "не отвечает" }
        ));
    }
    let checks = [
        (
            "github.com",
            "https://github.com/Olo478/lumen-os/releases/latest/download/lumen-update.txt",
        ),
        ("ya.ru", "https://ya.ru/"),
    ];
    let mut dns_fail_all = true;
    let mut last_err: Option<HttpFail> = None;
    for (host, url) in checks {
        match http_check(url) {
            Ok(code) => {
                crate::klog(&format!("network check: {} -> HTTP {}", host, code));
                if (200..400).contains(&code) {
                    s.push_str(&format!("интернет — доступен (HTTP {}, {})", code, host));
                    return (true, s);
                }
                dns_fail_all = false;
                last_err = Some(HttpFail {
                    code: 0,
                    text: format!("HTTP {} от {}", code, host),
                });
            }
            Err(e) => {
                crate::klog(&format!("network check: {} -> ошибка: {}", host, e.text));
                if !is_dns_fail(&e) {
                    dns_fail_all = false;
                }
                last_err = Some(e);
            }
        }
    }
    if dns_fail_all && set_dns_fallback() {
        for (host, url) in &checks {
            match http_check(url) {
                Ok(code) => {
                    crate::klog(&format!(
                        "network check: {} -> HTTP {} (после смены DNS)",
                        host, code
                    ));
                    if (200..400).contains(&code) {
                        s.push_str(&format!(
                            "интернет — доступен (HTTP {}, {}, запасной DNS)",
                            code, host
                        ));
                        return (true, s);
                    }
                }
                Err(e) => {
                    crate::klog(&format!(
                        "network check: {} -> ошибка: {} (после смены DNS)",
                        host, e.text
                    ));
                }
            }
        }
    }
    let detail = if dns_fail_all {
        "DNS не отвечает: github.com и ya.ru не разрешаются — проверьте службу VMware NAT Service или DNS".to_string()
    } else {
        match last_err {
            Some(e) if !e.text.is_empty() => format!("нет ответа: {}", short_fail(&e.text)),
            _ => "нет ответа".to_string(),
        }
    };
    s.push_str(&format!("интернет — не отвечает ({})", detail));
    (false, s)
}

pub fn apply_static(name: &str, ip: &str, mask: &str, gw: &str, dns: &str) -> (bool, String) {
    let ip_t = ip.trim();
    if !is_valid_ipv4(ip_t) {
        return (false, "Укажите IP-адрес, например 192.168.1.50".to_string());
    }
    let mask_s = match normalize_mask(mask) {
        Some(m) => m,
        None => return (false, "Маска: 255.255.255.0 или префикс 24".to_string()),
    };
    let gw_t = gw.trim();
    if !gw_t.is_empty() && !is_valid_ipv4(gw_t) {
        return (false, "Шлюз указан неверно (пример: 192.168.1.1)".to_string());
    }
    let dns_list = match parse_dns(dns) {
        Ok(v) => v,
        Err(e) => return (false, e),
    };
    let _ = run(&["ifconfig", name, "up"]);
    let (ok, out) = run(&["ifconfig", name, ip_t, "netmask", &mask_s, "up"]);
    if !ok {
        return (false, format!("ifconfig: {}", tail_line(&out)));
    }
    let _ = run(&["route", "del", "default"]);
    if !gw_t.is_empty() {
        let (gok, gout) = run(&["route", "add", "default", "gw", gw_t, "dev", name]);
        if !gok {
            let (gok2, gout2) = run(&["route", "add", "default", "gw", gw_t]);
            let _ = gout;
            if !gok2 {
                return (
                    false,
                    format!("маршрут по умолчанию не добавлен: {}", tail_line(&gout2)),
                );
            }
        }
    }
    let mut rc = String::new();
    for d in &dns_list {
        rc.push_str(&format!("nameserver {}\n", d));
    }
    let _ = fs::write("/etc/resolv.conf", rc);
    (
        true,
        format!(
            "Применено: {} {}/{}",
            name,
            ip_t,
            mask_to_prefix(&mask_s).unwrap_or(24)
        ),
    )
}

/// Сеть из вывода `iw dev <if> scan`.
#[derive(Clone)]
struct WifiBss {
    /// SSID для показа (декодированный UTF-8, по возможности).
    ssid: String,
    /// Настоящие байты SSID (после декодирования `\xNN`).
    ssid_bytes: Vec<u8>,
    bssid: String,
    freq: u32,
    signal: i32,
    secured: bool,
    /// RSN: есть WPA2-PSK (AKM PSK).
    has_psk: bool,
    /// RSN: есть WPA2-PSK-SHA256 (WPA2-Personal с обязательным PMF).
    has_psk256: bool,
    /// RSN: есть WPA3-SAE.
    has_sae: bool,
    pmf_capable: bool,
    pmf_required: bool,
}

/// Декодирует SSID из вывода `iw scan`: iw печатает непечатаемые и не-ASCII
/// байты (например, кириллицу) как `\xNN`, а обратный слэш — как `\\`.
fn decode_iw_ssid(s: &str) -> Vec<u8> {
    fn hex(c: u8) -> Option<u8> {
        match c {
            b'0'..=b'9' => Some(c - b'0'),
            b'a'..=b'f' => Some(c - b'a' + 10),
            b'A'..=b'F' => Some(c - b'A' + 10),
            _ => None,
        }
    }
    let b = s.as_bytes();
    let mut out: Vec<u8> = Vec::with_capacity(b.len());
    let mut i = 0;
    while i < b.len() {
        if b[i] == b'\\' && i + 1 < b.len() {
            if b[i + 1] == b'\\' {
                out.push(b'\\');
                i += 2;
                continue;
            }
            if (b[i + 1] == b'x' || b[i + 1] == b'X') && i + 3 < b.len() {
                if let (Some(h), Some(l)) = (hex(b[i + 2]), hex(b[i + 3])) {
                    out.push((h << 4) | l);
                    i += 4;
                    continue;
                }
            }
        }
        out.push(b[i]);
        i += 1;
    }
    out
}

fn parse_iw_scan(text: &str) -> Vec<WifiBss> {
    let mut nets: Vec<WifiBss> = Vec::new();
    let mut cur: Option<WifiBss> = None;
    for line in text.lines() {
        let t = line.trim();
        if t.starts_with("BSS ") {
            if let Some(n) = cur.take() {
                if !n.ssid_bytes.is_empty() {
                    nets.push(n);
                }
            }
            let bssid = t[4..]
                .split(|c: char| c == '(' || c == ' ')
                .next()
                .unwrap_or("")
                .to_string();
            cur = Some(WifiBss {
                ssid: String::new(),
                ssid_bytes: Vec::new(),
                bssid,
                freq: 0,
                signal: -100,
                secured: false,
                has_psk: false,
                has_psk256: false,
                has_sae: false,
                pmf_capable: false,
                pmf_required: false,
            });
        } else if let Some(n) = cur.as_mut() {
            if let Some(rest) = line.trim_start().strip_prefix("SSID:") {
                let raw = rest.trim_end_matches('\r');
                let val = raw.strip_prefix(' ').unwrap_or(raw);
                let bytes = decode_iw_ssid(val);
                n.ssid = String::from_utf8_lossy(&bytes).to_string();
                n.ssid_bytes = bytes;
            } else if let Some(rest) = t.strip_prefix("freq:") {
                let num = rest.trim().split_whitespace().next().unwrap_or("0");
                n.freq = num.parse::<f32>().map(|v| v as u32).unwrap_or(0);
            } else if let Some(rest) = t.strip_prefix("signal:") {
                let num = rest.trim().split_whitespace().next().unwrap_or("-100");
                n.signal = num.parse::<f32>().map(|v| v as i32).unwrap_or(-100);
            } else if t.starts_with("RSN:") || t.starts_with("WPA:") {
                n.secured = true;
            } else if let Some(rest) = t.strip_prefix("* Authentication suites:") {
                for tok in rest.split_whitespace() {
                    match tok {
                        "PSK" => n.has_psk = true,
                        "PSK-SHA256" => n.has_psk256 = true,
                        "SAE" => n.has_sae = true,
                        _ => {}
                    }
                }
            } else if let Some(rest) = t.strip_prefix("* Capabilities:") {
                if rest.contains("MFP-capable") {
                    n.pmf_capable = true;
                }
                if rest.contains("MFP-required") {
                    n.pmf_required = true;
                }
            } else if t.starts_with("capability:") && t.contains("Privacy") {
                n.secured = true;
            }
        }
    }
    if let Some(n) = cur.take() {
        if !n.ssid_bytes.is_empty() {
            nets.push(n);
        }
    }
    nets
}

/// Запускает `iw dev <if> scan` (с выставлением домена RU) и возвращает все BSS.
fn iw_scan_bss(name: &str) -> Result<Vec<WifiBss>, String> {
    let _ = run(&["ifconfig", name, "up"]);
    // Для 5 ГГц нужен национальный регуляторный домен: при мировом country=00
    // каналы 5 ГГц помечены NO_IR, и скан/подключение по ним не работают.
    let _ = Command::new(IW)
        .args(["reg", "set", "RU"])
        .env("PATH", PATH_ENV)
        .output();
    let out = Command::new(IW)
        .args(["dev", name, "scan"])
        .env("PATH", PATH_ENV)
        .output()
        .map_err(|e| format!("iw не запустился: {}", e))?;
    if !out.status.success() {
        let err = String::from_utf8_lossy(&out.stderr).trim().to_string();
        let out_s = String::from_utf8_lossy(&out.stdout).trim().to_string();
        let msg = if !err.is_empty() { err } else { out_s };
        return Err(format!("Сканирование не удалось: {}", tail_line(&msg)));
    }
    Ok(parse_iw_scan(&String::from_utf8_lossy(&out.stdout)))
}

pub fn wifi_scan(name: &str) -> Result<Vec<WifiNet>, String> {
    let bss = iw_scan_bss(name)?;
    // Убираем дубли SSID, оставляя сеть с самым сильным сигналом.
    let mut best: Vec<WifiNet> = Vec::new();
    for n in bss {
        if n.ssid.is_empty() {
            continue;
        }
        let net = WifiNet {
            ssid: n.ssid,
            signal: n.signal,
            secured: n.secured,
        };
        if let Some(b) = best.iter_mut().find(|b| b.ssid == net.ssid) {
            if net.signal > b.signal {
                *b = net;
            }
        } else {
            best.push(net);
        }
    }
    best.sort_by(|a, b| b.signal.cmp(&a.signal));
    Ok(best)
}

fn wpa_escape(s: &str) -> String {
    s.replace('\\', "\\\\").replace('"', "\\\"")
}

fn clip_chars(s: &str, max: usize) -> String {
    if s.chars().count() <= max {
        s.to_string()
    } else {
        s.chars().take(max).collect::<String>() + "…"
    }
}

fn read_lossy(path: &str) -> String {
    fs::read(path)
        .map(|b| String::from_utf8_lossy(&b).to_string())
        .unwrap_or_default()
}

fn wpa_status(iface: &str) -> String {
    match Command::new(WPA_CLI)
        .args(["-i", iface, "-p", WPA_CTRL_DIR, "status"])
        .env("PATH", PATH_ENV)
        .output()
    {
        Ok(o) => {
            let out = String::from_utf8_lossy(&o.stdout).trim().to_string();
            if !out.is_empty() {
                out
            } else {
                let err = String::from_utf8_lossy(&o.stderr).trim().to_string();
                if err.is_empty() {
                    format!("wpa_cli: код {}", o.status.code().unwrap_or(-1))
                } else {
                    tail_line(&err)
                }
            }
        }
        Err(e) => format!("wpa_cli не запустился: {}", e),
    }
}

fn wifi_log_tail(log: &str, iface: &str, max: usize) -> Vec<String> {
    let prefix = format!("{}:", iface);
    // Служебные события при остановке демона (SIGTERM) — не диагностика:
    // без фильтра они вытесняют полезные строки о скане и ассоциации.
    let noise = |l: &str| -> bool {
        let low = l.to_lowercase();
        low.contains("dscp-policy")
            || low.contains("ctrl-event-terminating")
            || low.contains("cancelling scan request")
            || low.contains("cancelling authentication timeout")
            || low.contains("wpa_bss_flush")
            || low.contains("clear old pmk and ptk")
            || low.contains("request to deauthenticate")
            || low.contains("scanning -> disconnected")
            || low.contains("removing interface")
            || low.contains("wowlan status")
            || low.contains("deinit ifname")
            || low.contains("remove monitor interface")
            || low.contains("unsubscribe mgmt frames")
            || low.contains("stop p2p device")
            || low.contains("delete p2p device")
            // «Игнор-лист» BSSID (Added/Removed BSSID … ignore list …) — служебный
            // механизм повторов ассоциации, а не причина отказа.
            || low.contains("ignore list")
            // Наши же вызовы wpa_cli (status/scan_results) тоже пишутся в лог.
            || low.contains("control interface")
            // Переходы конечного автомата wpa_supplicant (State: A -> B) — не диагностика.
            || low.contains(": state: ")
            // Служебный отладочный вывод сканирования wpa_supplicant.
            || low.contains("shared radio frequencies")
            || low.contains("determining shared")
            || low.contains("completed iteration")
    };
    let interesting = |l: &str| -> bool {
        let low = l.to_lowercase();
        !noise(l)
            && (l.starts_with(&prefix)
                || l.contains("CTRL-EVENT")
                || l.contains("rfkill")
                || l.contains("reason=")
                || l.contains("4-Way")
                || l.contains("nl80211: Received scan results")
                || low.contains("received scan results")
                || low.contains("no suitable network")
                || low.contains("trying to associate")
                || low.contains("associated with")
                || low.contains("authentication")
                || low.contains("scan completed")
                || low.contains("skip rsn ie")
                || low.contains("fail")
                || low.contains("error"))
    };
    let clip = |l: &str| -> String {
        if l.chars().count() <= 90 {
            return l.to_string();
        }
        // Длинную строку обрезаем так, чтобы не потерять «reason=…» или
        // «status_code=…» в конце (CTRL-EVENT-SSID-TEMP-DISABLED … reason=WRONG_KEY
        // или CTRL-EVENT-AUTH-REJECT <MAC> … status_code=15).
        for key in ["reason=", "status_code="] {
            if let Some(pos) = l.find(key) {
                let tail = &l[pos..];
                let tail_n = tail.chars().count();
                if tail_n + 14 <= 90 {
                    let head_n = 90 - tail_n - 1;
                    let mut s: String = l.chars().take(head_n).collect();
                    s.push('…');
                    s.push_str(tail);
                    return s;
                }
            }
        }
        l.chars().take(90).collect::<String>() + "…"
    };
    let mut v: Vec<String> = log
        .lines()
        .map(|l| l.trim())
        .filter(|l| !l.is_empty() && interesting(l))
        .map(|l| clip(l))
        .collect();
    if v.is_empty() {
        v = log
            .lines()
            .map(|l| l.trim())
            .filter(|l| !l.is_empty() && !noise(l))
            .map(|l| clip(l))
            .collect();
    }
    // В хвосте показываем в первую очередь строку с явной причиной отказа
    // (reason=…, 4-Way Handshake failed, SSID-TEMP-DISABLED, reject, timed out):
    // после нескольких повторов причина уходит в начало лога, а в конце
    // остаются строки вроде «Postpone network selection…».
    let is_cause = |l: &str| -> bool {
        let low = l.to_lowercase();
        low.contains("reason=")
            || low.contains("4-way")
            || low.contains("handshake failed")
            || low.contains("ssid-temp-disabled")
            || low.contains("assoc-reject")
            || low.contains("auth-reject")
            || low.contains("timed out")
            || low.contains("no suitable network")
    };
    let cause = v.iter().rev().find(|l| is_cause(l)).cloned();
    let len = v.len();
    let mut tail: Vec<String> = if len > max { v.split_off(len - max) } else { v };
    if let Some(c) = cause {
        if !tail.iter().any(|x| x == &c) {
            if tail.len() >= max && max > 0 {
                tail.remove(0);
            }
            tail.insert(0, c);
        }
    }
    tail
}

fn cmd_text(prog: &str, args: &[&str]) -> String {
    match Command::new(prog)
        .args(args)
        .env("PATH", PATH_ENV)
        .output()
    {
        Ok(o) => {
            let mut s = String::from_utf8_lossy(&o.stdout).to_string();
            let e = String::from_utf8_lossy(&o.stderr);
            if !e.trim().is_empty() {
                if !s.is_empty() && !s.ends_with('\n') {
                    s.push('\n');
                }
                s.push_str(&e);
            }
            s
        }
        Err(e) => format!("(не запустился {}: {})", prog, e),
    }
}

/// Сводка кэшированных результатов сканирования (`iw dev <if> scan dump`):
/// какие сети и на каких частотах видит драйвер.
fn scan_dump_summary(name: &str) -> String {
    match Command::new(IW)
        .args(["dev", name, "scan", "dump"])
        .env("PATH", PATH_ENV)
        .output()
    {
        Ok(o) => {
            let list = parse_iw_scan(&String::from_utf8_lossy(&o.stdout));
            if list.is_empty() {
                return "(нет результатов сканирования)\n".to_string();
            }
            let mut s = String::new();
            for b in list {
                s.push_str(&format!(
                    "SSID=\"{}\" bssid={} freq={} signal={} secured={}\n",
                    b.ssid, b.bssid, b.freq, b.signal, b.secured
                ));
            }
            s
        }
        Err(e) => format!("(iw scan dump не запустился: {})\n", e),
    }
}

/// Сохраняет подробный отчёт о сбое Wi‑Fi в /tmp и в доступные внешние
/// каталоги (/mnt/...: общие папки VMware, данные, флешки), чтобы его можно
/// было переслать или сфотографировать.
fn save_wifi_report(
    name: &str,
    ssid: &str,
    diag: &str,
    status: &str,
    scan_note: &str,
    wpa_scan: &str,
    attempts: &[String],
) -> Vec<String> {
    let mut rep = String::new();
    rep.push_str("Lumen OS - диагностика Wi-Fi\n");
    rep.push_str(&format!(
        "interface: {}\nssid: {}\nresult: {}\nскан: {}\n\n",
        name, ssid, diag, scan_note
    ));
    rep.push_str("=== попытки подключения (стратегии защиты) ===\n");
    if attempts.is_empty() {
        rep.push_str("(нет)\n");
    } else {
        for a in attempts {
            rep.push_str(a);
            rep.push('\n');
        }
    }
    rep.push_str("\n=== wpa_cli status (последний) ===\n");
    rep.push_str(status.trim());
    rep.push_str("\n\n=== wpa_cli scan_results ===\n");
    if wpa_scan.trim().is_empty() {
        rep.push_str("(пусто)");
    } else {
        rep.push_str(wpa_scan.trim());
    }
    rep.push_str("\n\n=== iw scan dump (найденные сети) ===\n");
    rep.push_str(&scan_dump_summary(name));
    rep.push_str("\n=== wpa.log (последние 120 строк) ===\n");
    let log = read_lossy("/tmp/wpa.log");
    let lines: Vec<&str> = log.lines().collect();
    let start = lines.len().saturating_sub(120);
    for l in &lines[start..] {
        rep.push_str(l);
        rep.push('\n');
    }
    rep.push_str("\n=== iw dev ===\n");
    rep.push_str(&cmd_text(IW, &["dev"]));
    rep.push_str(&format!("\n=== iw dev {} link ===\n", name));
    rep.push_str(&cmd_text(IW, &["dev", name, "link"]));
    rep.push_str("\n=== iw reg get ===\n");
    rep.push_str(&cmd_text(IW, &["reg", "get"]));
    rep.push_str("\n=== rfkill ===\n");
    if let Ok(rd) = fs::read_dir("/sys/class/rfkill") {
        let mut ents: Vec<_> = rd.flatten().collect();
        ents.sort_by_key(|e| e.file_name());
        for e in ents {
            let nm = e.file_name().to_string_lossy().to_string();
            let base = e.path();
            let get = |f: &str| {
                fs::read_to_string(base.join(f))
                    .map(|s| s.trim().to_string())
                    .unwrap_or_default()
            };
            rep.push_str(&format!(
                "{}: name={} type={} soft={} hard={}\n",
                nm,
                get("name"),
                get("type"),
                get("soft"),
                get("hard")
            ));
        }
    }
    rep.push_str("\n=== /proc/modules (wifi/usb) ===\n");
    if let Ok(m) = fs::read_to_string("/proc/modules") {
        let keys = [
            "cfg80211", "mac80211", "iwl", "rtw", "rtl", "ath", "brcm", "mt76", "mwifiex",
            "usbhid", "xhci", "ehci", "ohci", "uhci",
        ];
        for l in m.lines() {
            let low = l.to_lowercase();
            if keys.iter().any(|k| low.contains(k)) {
                rep.push_str(l);
                rep.push('\n');
            }
        }
    }
    rep.push_str("\n=== dmesg (wifi/usb) ===\n");
    let dm = cmd_text(BUSYBOX, &["dmesg"]);
    let keys = [
        "wlan", "wifi", "wireless", "rfkill", "cfg80211", "mac80211", "iwl", "rtw", "rtl",
        "ath", "brcm", "mt76", "firmware", "usb", "xhci",
    ];
    let dlines: Vec<&str> = dm
        .lines()
        .filter(|l| {
            let low = l.to_lowercase();
            keys.iter().any(|k| low.contains(k))
        })
        .collect();
    let ds = dlines.len().saturating_sub(80);
    for l in &dlines[ds..] {
        rep.push_str(l);
        rep.push('\n');
    }
    let _ = fs::write("/tmp/wifi-diagnostics.txt", &rep);
    let mut saved: Vec<String> = Vec::new();
    if let Ok(mounts) = fs::read_to_string("/proc/mounts") {
        for line in mounts.lines() {
            let mut it = line.split_whitespace();
            let _dev = it.next();
            let mp = match it.next() {
                Some(m) => m,
                None => continue,
            };
            if !mp.starts_with("/mnt/") || mp.starts_with("/mnt/install") {
                continue;
            }
            let p = Path::new(mp).join("wifi-diagnostics.txt");
            if fs::write(&p, &rep).is_ok() {
                saved.push(p.to_string_lossy().to_string());
            }
        }
    }
    saved
}

/// Вариант защиты в network-блоке wpa_supplicant: одна «стратегия» подключения.
#[derive(Clone, PartialEq)]
struct WifiStrategy {
    /// Короткое имя для сообщений и отчёта.
    label: &'static str,
    /// Значение key_mgmt (или NONE для открытой сети).
    key_mgmt: &'static str,
    /// ieee80211w: 0 — PMF выключен, 1 — опционально, 2 — обязателен.
    pmf: u8,
    /// Включить глобальный sae_pwe=2 (H2E + hunting-and-pecking) для SAE.
    sae_both: bool,
}

/// Порядок стратегий по RSN-сведениям из скана (объединённым по всем BSS
/// выбранного SSID). Первой идёт наиболее вероятная и совместимая защита;
/// если она не подходит (AP отклонил ассоциацию/аутентификацию или не
/// принял параметры защиты), переходим к следующей.
fn wifi_strategies(bsses: &[WifiBss], pass: &str) -> Vec<WifiStrategy> {
    let mut out: Vec<WifiStrategy> = Vec::new();
    let mut add = |label: &'static str, key_mgmt: &'static str, pmf: u8, sae_both: bool| {
        let st = WifiStrategy {
            label,
            key_mgmt,
            pmf,
            sae_both,
        };
        if !out
            .iter()
            .any(|x| x.key_mgmt == st.key_mgmt && x.pmf == st.pmf && x.sae_both == st.sae_both)
        {
            out.push(st);
        }
    };
    let any = !bsses.is_empty();
    let secured = bsses.iter().any(|b| b.secured);
    if pass.is_empty() || (any && !secured) {
        // Открытая сеть (или пароль не задан — подключаемся без ключа).
        add("открытая сеть", "NONE", 0, false);
        return out;
    }
    let psk = bsses.iter().any(|b| b.has_psk);
    let psk_plain = bsses.iter().any(|b| b.has_psk && !b.pmf_required);
    let psk256 = bsses.iter().any(|b| b.has_psk256);
    let sae = bsses.iter().any(|b| b.has_sae);
    if psk || psk256 || sae {
        if psk_plain {
            add("WPA2-PSK", "WPA-PSK", 0, false);
        }
        if psk {
            // PSK с обязательным PMF (MFP-required) или запасной вариант,
            // если AP не принял ассоциацию без PMF.
            add("WPA2-PSK + PMF", "WPA-PSK", 2, false);
        }
        if psk256 {
            add("WPA2-PSK-SHA256", "WPA-PSK-SHA256", 2, false);
        }
        if sae {
            add("WPA3-SAE", "SAE", 2, false);
            add("WPA3-SAE (H2E)", "SAE", 2, true);
        }
        // Общий переходный вариант WPA2/WPA3: wpa_supplicant сам выберет
        // PSK или SAE в зависимости от AP.
        add("WPA2/WPA3 (PSK+SAE)", "WPA-PSK SAE", 1, false);
        if !psk {
            // Скан не показал PSK (WPA3-SAE или ошибка разбора RSN): в конце
            // пробуем обычный WPA2-PSK.
            add("WPA2-PSK", "WPA-PSK", 0, false);
        }
    } else {
        // Защищённая сеть с неизвестным AKM (WPA-Enterprise, WPA1 и т. п.)
        // или сеть не найдена при скане (возможно, скрытая): пробуем основные.
        add("WPA2-PSK", "WPA-PSK", 0, false);
        add("WPA2/WPA3 (PSK+SAE)", "WPA-PSK SAE", 1, false);
        add("WPA3-SAE", "SAE", 2, false);
    }
    out
}

fn wpa_conf_text(
    ssid_hex: &str,
    pass: &str,
    st: &WifiStrategy,
    freqs: &[u32],
    bssid: Option<&str>,
) -> String {
    let mut cfg = format!("ctrl_interface={}\ncountry=RU\nap_scan=1\n", WPA_CTRL_DIR);
    if st.sae_both {
        // sae_pwe — глобальный параметр: 2 = и hunting-and-pecking, и H2E.
        cfg.push_str("sae_pwe=2\n");
    }
    cfg.push_str("\nnetwork={\n");
    // ssid в hex — не зависит от экранирования кавычек и не-ASCII символов.
    cfg.push_str(&format!("    ssid={}\n", ssid_hex));
    if st.key_mgmt == "NONE" {
        cfg.push_str("    key_mgmt=NONE\n");
    } else {
        cfg.push_str(&format!(
            "    psk=\"{}\"\n    key_mgmt={}\n",
            wpa_escape(pass),
            st.key_mgmt
        ));
        if st.pmf > 0 {
            cfg.push_str(&format!("    ieee80211w={}\n", st.pmf));
        }
    }
    // scan_ssid=1 — искать и скрытые сети (probe-запросы с нужным SSID).
    cfg.push_str("    scan_ssid=1\n");
    if !freqs.is_empty() {
        // Частоты всех найденных BSS этой сети (и 2,4, и 5 ГГц), без лишних
        // каналов. BSSID не фиксируем: если одна точка доступа отклоняет
        // ассоциацию, wpa_supplicant сам занесёт её в ignore-list и попробует
        // следующую точку того же SSID.
        let list: Vec<String> = freqs.iter().map(|f| f.to_string()).collect();
        cfg.push_str(&format!("    scan_freq={}\n", list.join(" ")));
    }
    // Привязка к конкретной точке (только для повторных попыток по одной BSS).
    if let Some(b) = bssid {
        if !b.is_empty() {
            cfg.push_str(&format!("    bssid={}\n", b));
        }
    }
    cfg.push_str("}\n");
    cfg
}

/// Итог неудачной попытки подключения с данной стратегией.
struct AttemptFail {
    /// Короткая причина для сообщения: «за N с соединение не установлено»,
    /// «отказ ассоциации (ASSOC-REJECT, status_code=16)», «пароль отклонён …» и т. п.
    reason: String,
    status: String,
    log: String,
    wpa_scan: String,
    /// Сбой на первичном PSK 4-Way Handshake (wpa_supplicant: reason=WRONG_KEY).
    wrong_key: bool,
}

/// Счётчики обмена 4-Way Handshake: M1 принято, M2 отправлено, M3 принято,
/// M4 отправлено. Если M1 повторяется, а M3 нет — AP не принял M2 (ключ или
/// параметры) либо не прислал M3; если M1 нет вовсе — EAPOL не дошёл.
fn four_way_counts(log: &str) -> (usize, usize, usize, usize) {
    (
        log.matches("RX message 1 of 4-Way Handshake").count(),
        log.matches("Sending EAPOL-Key 2/4").count(),
        log.matches("RX message 3 of 4-Way Handshake").count(),
        log.matches("Sending EAPOL-Key 4/4").count(),
    )
}

fn four_way_summary(log: &str) -> Option<String> {
    let (m1, m2, m3, m4) = four_way_counts(log);
    if m1 + m2 + m3 + m4 == 0 {
        None
    } else {
        Some(format!("M1×{}, M2×{}, M3×{}, M4×{}", m1, m2, m3, m4))
    }
}

/// Строка ошибки после отправки M4 (между «Sending EAPOL-Key 4/4» и отказом
/// 4-way): сбой установки PTK/GTK/IGTK в драйвере или отсутствие GTK в M3.
/// Именно она показывает настоящую причину WRONG_KEY, когда M3 и M4 уже прошли.
fn post_m4_failure(log: &str, iface: &str) -> Option<String> {
    let p = log.rfind("Sending EAPOL-Key 4/4")?;
    let after = &log[p..];
    let mut end = after.len();
    for key in [
        "4-Way Handshake failed",
        "CTRL-EVENT-SSID-TEMP-DISABLED",
        "CTRL-EVENT-DISCONNECTED",
    ] {
        if let Some(q) = after.find(key) {
            if q > 0 && q < end {
                end = q;
            }
        }
    }
    let seg = &after[..end];
    let prefix = format!("{}: ", iface);
    let known = [
        "Failed to set PTK",
        "No GTK KDE",
        "Failed to configure GTK",
        "Failed to configure IGTK",
        "Failed to install GTK",
        "Failed to install",
        "Invalid EAPOL-Key MIC",
        "set_key failed",
    ];
    let mut primary: Option<String> = None;
    let mut secondary: Option<String> = None;
    for l in seg.lines() {
        let mut t = l.trim();
        if let Some(rest) = t.strip_prefix(&prefix) {
            t = rest.trim();
        }
        if t.is_empty() {
            continue;
        }
        let low = t.to_lowercase();
        if known.iter().any(|k| low.contains(&k.to_lowercase())) {
            if primary.is_none() {
                primary = Some(t.to_string());
            }
        } else if secondary.is_none()
            && (low.contains("nl80211:") || low.contains("failed") || low.contains("error"))
        {
            secondary = Some(t.to_string());
        }
    }
    match (primary, secondary) {
        (Some(a), Some(b)) => Some(format!("{} [{}]", a, clip_chars(&b, 40))),
        (Some(a), None) => Some(a),
        (None, Some(b)) => Some(b),
        (None, None) => None,
    }
}

/// BSSID точки, на которой шёл 4-Way Handshake (из лога wpa_supplicant).
fn assoc_bssid_from_log(log: &str) -> Option<String> {
    for key in ["RX message 1 of 4-Way Handshake from ", "Associated with "] {
        if let Some(p) = log.rfind(key) {
            let rest = &log[p + key.len()..];
            let b: String = rest
                .chars()
                .take_while(|c| c.is_ascii_hexdigit() || *c == ':')
                .collect::<String>()
                .to_ascii_lowercase();
            if b.contains(':') && b.len() >= 11 {
                return Some(b);
            }
        }
    }
    None
}

enum AttemptOutcome {
    Connected(std::process::Child),
    WrongPassword(AttemptFail),
    Failed(AttemptFail),
}

fn reject_bssid(line: &str) -> Option<String> {
    let rest = if let Some(p) = line.find("bssid=") {
        &line[p + 6..]
    } else if let Some(p) = line.find("CTRL-EVENT-AUTH-REJECT") {
        // WPA_EVENT_AUTH_REJECT печатается как «CTRL-EVENT-AUTH-REJECT <MAC> …»
        line[p + "CTRL-EVENT-AUTH-REJECT".len()..].trim_start()
    } else {
        return None;
    };
    let b: String = rest
        .chars()
        .take_while(|c| c.is_ascii_hexdigit() || *c == ':')
        .collect::<String>()
        .to_ascii_lowercase();
    if b.contains(':') && b.len() >= 11 {
        Some(b)
    } else {
        None
    }
}

#[allow(clippy::too_many_arguments)]
fn run_wifi_attempt(
    name: &str,
    ssid_hex: &str,
    st: &WifiStrategy,
    pass: &str,
    freqs: &[u32],
    known_bssids: &[String],
    bssid: Option<&str>,
    attempt_ms: u64,
) -> AttemptOutcome {
    let fail = |reason: String, status: String, log: String, wpa_scan: String| AttemptFail {
        reason,
        status,
        log,
        wpa_scan,
        wrong_key: false,
    };
    let cfg = wpa_conf_text(ssid_hex, pass, st, freqs, bssid);
    if let Err(e) = fs::write("/tmp/wpa.conf", &cfg) {
        return AttemptOutcome::Failed(fail(
            format!("не удалось записать конфиг wpa_supplicant: {}", e),
            String::new(),
            String::new(),
            String::new(),
        ));
    }
    // В сборке wpa_supplicant без CONFIG_DEBUG_FILE нет опции -f, поэтому
    // запускаем его в фоне (без -B) и перенаправляем stdout/stderr в /tmp/wpa.log.
    let log_file = match fs::File::create("/tmp/wpa.log") {
        Ok(f) => f,
        Err(e) => {
            return AttemptOutcome::Failed(fail(
                format!("не удалось создать /tmp/wpa.log: {}", e),
                String::new(),
                String::new(),
                String::new(),
            ))
        }
    };
    let log_err = match log_file.try_clone() {
        Ok(f) => f,
        Err(e) => {
            return AttemptOutcome::Failed(fail(
                format!("не удалось открыть лог wpa_supplicant: {}", e),
                String::new(),
                String::new(),
                String::new(),
            ))
        }
    };
    let mut child = match Command::new(WPA_SUPPLICANT)
        .args(["-i", name, "-c", "/tmp/wpa.conf", "-D", "nl80211", "-d"])
        .stdin(Stdio::null())
        .stdout(Stdio::from(log_file))
        .stderr(Stdio::from(log_err))
        .env("PATH", PATH_ENV)
        .spawn()
    {
        Ok(c) => c,
        Err(e) => {
            return AttemptOutcome::Failed(fail(
                format!("wpa_supplicant не запустился: {}", e),
                String::new(),
                String::new(),
                String::new(),
            ))
        }
    };
    let _ = fs::write("/tmp/wpa.pid", format!("{}\n", child.id()));
    let start = Instant::now();
    let limit = Duration::from_millis(attempt_ms);
    let mut last_status = String::new();
    let mut connected = false;
    let mut exited: Option<std::process::ExitStatus> = None;
    let mut wrong_key = false;
    let mut sae_wrong = false;
    let mut failure: Option<String> = None;
    let mut first_reject: Option<Instant> = None;
    let mut last_skip: Option<(usize, Instant)> = None;
    let mut poll_i: u32 = 0;
    loop {
        std::thread::sleep(Duration::from_millis(250));
        // Состояние спрашиваем у wpa_cli (лог может быть буферизован).
        if poll_i % 2 == 0 {
            last_status = wpa_status(name);
            if last_status.contains("wpa_state=COMPLETED") {
                connected = true;
                break;
            }
        }
        poll_i += 1;
        if let Ok(Some(ex)) = child.try_wait() {
            exited = Some(ex);
            break;
        }
        let log = read_lossy("/tmp/wpa.log");
        if log.contains("CTRL-EVENT-CONNECTED") {
            connected = true;
            break;
        }
        // Сбой на первичном PSK 4-Way Handshake: wpa_supplicant печатает
        // reason=WRONG_KEY, хотя could_be_psk_mismatch() срабатывает при любом
        // обрыве на этом этапе. Завершаем попытку; wifi_connect попробует
        // другие стратегии и точки доступа, а если все не помогут — вернётся к
        // этой причине.
        if log.contains("reason=WRONG_KEY") {
            wrong_key = true;
            break;
        }
        // Повторные неудачи заставили wpa_supplicant временно отключить сеть
        // (CONN_FAILED и т. п.) — эта стратегия исчерпана.
        if let Some(l) = log
            .lines()
            .rev()
            .find(|l| l.contains("CTRL-EVENT-SSID-TEMP-DISABLED"))
        {
            let mut r = String::new();
            if let Some(p) = l.find("reason=") {
                r = l[p + 7..].split_whitespace().next().unwrap_or("").to_string();
            }
            let txt = if r.is_empty() {
                "сеть временно отключена wpa_supplicant".to_string()
            } else {
                format!("сеть временно отключена wpa_supplicant (reason={})", r)
            };
            failure = Some(txt);
            break;
        }
        // ASSOC-REJECT / AUTH-REJECT: wpa_supplicant сам заносит отклонённый
        // BSSID в ignore-list и через 0,1–1 с пробует следующую точку доступа
        // того же SSID. Ждём, пока не будут отклонены все известные BSSID или
        // не выйдет время на перебор (4,5 с с первого отказа).
        let mut rejected: Vec<String> = Vec::new();
        let mut last_reject = String::new();
        for l in log.lines() {
            if l.contains("CTRL-EVENT-ASSOC-REJECT") || l.contains("CTRL-EVENT-AUTH-REJECT") {
                last_reject = l.trim().to_string();
                if let Some(b) = reject_bssid(l) {
                    if !rejected.contains(&b) {
                        rejected.push(b);
                    }
                }
            }
        }
        if !last_reject.is_empty() {
            let now = Instant::now();
            let first = *first_reject.get_or_insert(now);
            let all_rejected = !known_bssids.is_empty()
                && known_bssids
                    .iter()
                    .all(|kb| rejected.iter().any(|r| r.eq_ignore_ascii_case(kb)));
            if all_rejected || now.saturating_duration_since(first) >= Duration::from_millis(4500) {
                let (ev, kind) = if last_reject.contains("CTRL-EVENT-AUTH-REJECT") {
                    ("AUTH-REJECT", "отказ аутентификации")
                } else {
                    ("ASSOC-REJECT", "отказ ассоциации")
                };
                let mut code = String::new();
                if let Some(p) = last_reject.find("status_code=") {
                    let c: String = last_reject[p + 12..]
                        .chars()
                        .take_while(|c| c.is_ascii_digit())
                        .collect();
                    if !c.is_empty() {
                        code = format!(", status_code={}", c);
                    }
                }
                let to = if last_reject.contains("timeout") {
                    ", timeout"
                } else {
                    ""
                };
                // AUTH-REJECT при SAE со status_code=15 (challenge failure):
                // неверный пароль; WRONG_KEY для SAE wpa_supplicant не печатает.
                if ev == "AUTH-REJECT"
                    && last_reject.contains("auth_type=3")
                    && last_reject.contains("status_code=15")
                {
                    sae_wrong = true;
                    break;
                }
                failure = Some(format!("{} ({}{}{})", kind, ev, code, to));
                break;
            }
        }
        // AP не подходит по параметрам защиты (skip RSN IE …): если после
        // такой строки wpa_supplicant так и не начал аутентификацию или
        // ассоциацию — стратегия не подходит, не ждём таймаута.
        if let Some(pos) = log.rfind("skip RSN IE") {
            let after = &log[pos..];
            let tries_assoc = after.contains("Trying to")
                || after.contains("Authenticate (")
                || after.contains("Associated with")
                || after.contains("CTRL-EVENT-AUTH-REJECT")
                || after.contains("CTRL-EVENT-ASSOC-REJECT")
                || after.contains("CTRL-EVENT-CONNECTED");
            if tries_assoc {
                last_skip = None;
            } else {
                let now = Instant::now();
                match last_skip {
                    Some((p, t)) if p == pos => {
                        if now.saturating_duration_since(t) >= Duration::from_millis(2500) {
                            let line = after.lines().next().unwrap_or("skip RSN IE").trim();
                            let why = line
                                .split("skip RSN IE")
                                .nth(1)
                                .unwrap_or("")
                                .trim()
                                .trim_start_matches('-')
                                .trim();
                            let txt = if why.is_empty() {
                                "не подходит защита (skip RSN IE)".to_string()
                            } else {
                                format!("не подходит защита (skip RSN IE — {})", clip_chars(why, 60))
                            };
                            failure = Some(txt);
                            break;
                        }
                    }
                    _ => last_skip = Some((pos, now)),
                }
            }
        }
        if start.elapsed() >= limit {
            break;
        }
    }
    if connected {
        return AttemptOutcome::Connected(child);
    }
    let exited_early = exited.is_some();
    let status_now = if exited_early {
        last_status.clone()
    } else {
        wpa_status(name)
    };
    let wpa_scan = if exited_early {
        String::new()
    } else {
        cmd_text(WPA_CLI, &["-i", name, "-p", WPA_CTRL_DIR, "scan_results"])
    };
    // Останавливаем демон (SIGTERM, затем SIGKILL), чтобы стек stdio сбросил
    // лог на диск; при раннем выходе он уже завершился.
    if !exited_early {
        unsafe {
            libc::kill(child.id() as i32, libc::SIGTERM);
        }
        let mut done = false;
        for _ in 0..10 {
            if let Ok(Some(_)) = child.try_wait() {
                done = true;
                break;
            }
            std::thread::sleep(Duration::from_millis(100));
        }
        if !done {
            let _ = child.kill();
            let _ = child.wait();
        }
    }
    let log = read_lossy("/tmp/wpa.log");
    let reason = if wrong_key {
        let (m1, m2, m3, m4) = four_way_counts(&log);
        if m3 > 0 && m4 > 0 {
            // M3 принят (MIC сошёлся), M4 отправлен — пароль/PSK подошли, а сбой
            // произошёл после M4: установка PTK/GTK/IGTK или AP не прислал GTK в M3.
            let sum = if (m1, m2, m3, m4) == (1, 1, 1, 1) {
                "M1–M4 по разу".to_string()
            } else {
                format!("M1×{}, M2×{}, M3×{}, M4×{}", m1, m2, m3, m4)
            };
            let mut s = format!("4-way прошёл (пароль подошёл; {}), сбой ключей", sum);
            match post_m4_failure(&log, name) {
                Some(d) => {
                    s.push_str(": ");
                    s.push_str(&clip_chars(&d, 75));
                }
                None => s.push_str(" после M4 (WRONG_KEY)"),
            }
            s
        } else {
            let mut s = String::from("пароль отклонён: 4-Way Handshake failed (WRONG_KEY");
            if let Some(sum) = four_way_summary(&log) {
                s.push_str("; ");
                s.push_str(&sum);
            }
            s.push(')');
            s
        }
    } else if sae_wrong {
        "пароль отклонён: SAE AUTH-REJECT (status_code=15)".to_string()
    } else if let Some(f) = failure {
        f
    } else if let Some(st) = exited.as_ref() {
        let code = st
            .code()
            .map(|c| c.to_string())
            .unwrap_or_else(|| "signal".to_string());
        format!("wpa_supplicant завершился (код {})", code)
    } else {
        let secs = (start.elapsed().as_millis() + 999) / 1000;
        format!("за {} с соединение не установлено", secs.max(1))
    };
    let bad_pass = wrong_key || sae_wrong;
    let mut f = fail(reason, status_now, log, wpa_scan);
    f.wrong_key = bad_pass;
    if bad_pass {
        AttemptOutcome::WrongPassword(f)
    } else {
        AttemptOutcome::Failed(f)
    }
}

pub fn wifi_connect(name: &str, ssid: &str, pass: &str) -> (bool, String) {
    let ssid = ssid.trim();
    if ssid.is_empty() {
        return (false, "Выберите сеть или введите SSID".to_string());
    }
    let pass = pass.trim();
    if !pass.is_empty() && pass.len() < 8 {
        return (false, "Пароль WPA должен быть не короче 8 символов".to_string());
    }
    let _ = fs::create_dir_all(WPA_CTRL_DIR);
    // Сначала останавливаем прежний демон и поднимаем интерфейс, затем сканируем:
    // узнаём частоты и BSSID всех точек доступа выбранной сети (2,4 и 5 ГГц).
    wifi_disconnect(name);
    let _ = run(&["ifconfig", name, "up"]);
    let _ = Command::new(IW)
        .args(["reg", "set", "RU"])
        .env("PATH", PATH_ENV)
        .output();
    std::thread::sleep(Duration::from_millis(300));

    let target_bytes = ssid.as_bytes().to_vec();
    let mut found_list: Vec<WifiBss> = Vec::new();
    let mut scan_err = String::new();
    match iw_scan_bss(name) {
        Ok(list) => {
            for b in list {
                // SSID из iw scan может быть экранирован (\xNN — кириллица и
                // т. п.); сверяем и байты, и декодированную строку.
                if b.ssid_bytes == target_bytes || b.ssid == ssid {
                    found_list.push(b);
                }
            }
        }
        Err(e) => scan_err = e,
    }
    found_list.sort_by(|a, b| b.signal.cmp(&a.signal));
    let found = found_list.first().cloned();
    let scan_note = if let Some(b) = &found {
        let mut s = format!(
            "сеть найдена: {} МГц, {} дБм, bssid {}",
            b.freq, b.signal, b.bssid
        );
        if found_list.len() > 1 {
            s.push_str(&format!(" (точек SSID: {})", found_list.len()));
        }
        s
    } else if !scan_err.is_empty() {
        format!("сканирование: {}", scan_err)
    } else {
        "при сканировании сеть не найдена (скрытая сеть?)".to_string()
    };
    let ssid_bytes: Vec<u8> = found
        .as_ref()
        .map(|b| b.ssid_bytes.clone())
        .unwrap_or(target_bytes);
    let mut ssid_hex = String::with_capacity(ssid_bytes.len() * 2);
    for b in &ssid_bytes {
        ssid_hex.push_str(&format!("{:02x}", b));
    }
    // Частоты всех найденных BSS этой сети и их BSSID (для контроля перебора).
    let mut freqs: Vec<u32> = Vec::new();
    for b in &found_list {
        if b.freq > 0 && !freqs.contains(&b.freq) {
            freqs.push(b.freq);
        }
    }
    let known_bssids: Vec<String> = found_list
        .iter()
        .filter(|b| !b.bssid.is_empty())
        .map(|b| b.bssid.to_ascii_lowercase())
        .collect();
    let strategies = wifi_strategies(&found_list, pass);

    // План попытки: стратегия защиты, опционально привязка к одной точке (BSSID)
    // и частоты для сканирования.
    struct AttemptPlan {
        st: WifiStrategy,
        bssid: Option<String>,
        freqs: Vec<u32>,
        label: String,
    }
    let mut queue: std::collections::VecDeque<AttemptPlan> = strategies
        .into_iter()
        .map(|st| AttemptPlan {
            label: st.label.to_string(),
            st,
            bssid: None,
            freqs: freqs.clone(),
        })
        .collect();
    // Различные точки доступа этого SSID (BSSID, частота) по убыванию сигнала.
    let mut bss_points: Vec<(String, u32)> = Vec::new();
    for b in &found_list {
        let id = b.bssid.to_ascii_lowercase();
        if !id.is_empty() && !bss_points.iter().any(|(x, _)| *x == id) {
            bss_points.push((id, b.freq));
        }
    }

    let total_start = Instant::now();
    const TOTAL_MS: u64 = 45_000;
    let mut attempts: Vec<String> = Vec::new();
    let mut last_fail: Option<AttemptFail> = None;
    let mut last_wrong: Option<AttemptFail> = None;
    let mut expanded_after_wrong = false;
    let mut plan_no: usize = 0;
    while let Some(plan) = queue.pop_front() {
        let left = TOTAL_MS.saturating_sub(total_start.elapsed().as_millis() as u64);
        if plan_no > 0 {
            if left < 3000 {
                break;
            }
            // Даём драйверу мгновение после остановки предыдущего демона.
            std::thread::sleep(Duration::from_millis(200));
        }
        plan_no += 1;
        let base_ms = if found.is_none() { 18_000 } else { 15_000 };
        let attempt_ms = base_ms.min(left.max(3000));
        let t0 = Instant::now();
        // Для попытки с привязкой к точке «все BSS отклонены» = только эта точка.
        let known_for_attempt: Vec<String> = match &plan.bssid {
            Some(b) => vec![b.clone()],
            None => known_bssids.clone(),
        };
        let outcome = run_wifi_attempt(
            name,
            &ssid_hex,
            &plan.st,
            pass,
            &plan.freqs,
            &known_for_attempt,
            plan.bssid.as_deref(),
            attempt_ms,
        );
        match outcome {
            AttemptOutcome::Connected(mut child) => {
                // Соединение установлено: демон продолжает работать, забираем
                // его в фоновый поток, чтобы процесс не остался зомби при выходе.
                std::thread::spawn(move || {
                    let _ = child.wait();
                });
                let (ok, out) = run_udhcpc(name);
                if ok {
                    // Сбитые часы RTC мешают HTTPS (сертификат «ещё не действует»,
                    // curl код 60): синхронизируем время в фоне, не задерживая ответ.
                    std::thread::spawn(|| {
                        let _ = crate::timesync::sync(false, None);
                    });
                    let iface = read_iface(name);
                    return (true, format!("Wi-Fi «{}» подключена, IP {}", ssid, iface.ip));
                }
                return (
                    false,
                    format!(
                        "Wi-Fi «{}»: сеть найдена, но DHCP не выдал адрес ({})",
                        ssid,
                        tail_line(&out)
                    ),
                );
            }
            AttemptOutcome::WrongPassword(f) => {
                let secs = t0.elapsed().as_secs_f32();
                let mut line = format!("{}: {} ({:.1} с)", plan.label, f.reason, secs);
                let tail = wifi_log_tail(&f.log, name, 2);
                if !tail.is_empty() {
                    line.push_str(&format!("\n    {}", clip_chars(&tail.join(" | "), 180)));
                }
                attempts.push(line);
                // Сбой 4-way с PSK — не повод сразу объявлять пароль неверным:
                // could_be_psk_mismatch() в wpa_supplicant срабатывает при любом
                // обрыве на первичном 4-way (кратковременный сбой, другая точка
                // SSID, другой вариант защиты). Пробуем остальные стратегии и
                // точки, а причину запоминаем для итогового сообщения.
                let failed_bssid = assoc_bssid_from_log(&f.log);
                last_wrong = Some(f);
                if !expanded_after_wrong {
                    expanded_after_wrong = true;
                    let mut points = bss_points.clone();
                    // Точку, на которой сорвался 4-way, пробуем последней.
                    if let Some(fb) = &failed_bssid {
                        if let Some(pos) = points.iter().position(|(id, _)| id == fb) {
                            let p = points.remove(pos);
                            points.push(p);
                        }
                    }
                    if points.is_empty() {
                        queue.push_front(AttemptPlan {
                            label: format!("{} (повтор)", plan.st.label),
                            st: plan.st.clone(),
                            bssid: None,
                            freqs: plan.freqs.clone(),
                        });
                    } else {
                        for (id, freq) in points.into_iter().rev() {
                            queue.push_front(AttemptPlan {
                                label: format!("{} @ {}", plan.st.label, id),
                                st: plan.st.clone(),
                                bssid: Some(id),
                                freqs: if freq > 0 { vec![freq] } else { Vec::new() },
                            });
                        }
                    }
                }
            }
            AttemptOutcome::Failed(f) => {
                let secs = t0.elapsed().as_secs_f32();
                let mut line = format!("{}: {} ({:.1} с)", plan.label, f.reason, secs);
                let tail = wifi_log_tail(&f.log, name, 2);
                if !tail.is_empty() {
                    line.push_str(&format!("\n    {}", clip_chars(&tail.join(" | "), 180)));
                }
                attempts.push(line);
                last_fail = Some(f);
            }
        }
    }

    let f = last_wrong.or(last_fail).unwrap_or_else(|| AttemptFail {
        reason: "нет доступных стратегий подключения".to_string(),
        status: String::new(),
        log: String::new(),
        wpa_scan: String::new(),
        wrong_key: false,
    });
    let mut parts: Vec<String> = Vec::new();
    parts.push(f.reason.clone());
    if !f.wrong_key {
        // Причина сбоя пароля самодостаточна (WRONG_KEY, счётчики M1..M4 или
        // строка сбоя после M4), поэтому хвост к ней не добавляем — сообщение
        // должно помещаться в две строки интерфейса.
        if let Some(l) = f.status.lines().find(|l| l.starts_with("wpa_state=")) {
            parts.push(l.trim().to_string());
        } else if !f.status.trim().is_empty() && !f.status.starts_with("Failed to connect to non-global")
        {
            if let Some(l) = f.status.lines().last() {
                let t = l.trim();
                if !t.is_empty() {
                    parts.push(t.to_string());
                }
            }
        }
        let tail = wifi_log_tail(&f.log, name, 2);
        if !tail.is_empty() {
            parts.push(tail.join(" | "));
        }
    }
    let mut diag = parts.join("; ");
    if diag.chars().count() > 240 {
        diag = clip_chars(&diag, 240);
    }
    let saved = save_wifi_report(
        name,
        ssid,
        &diag,
        &f.status,
        &scan_note,
        &f.wpa_scan,
        &attempts,
    );
    if let Some(p) = saved.first() {
        diag.push_str(&format!(" [отчёт: {}]", p));
    }
    wifi_disconnect(name);
    (false, format!("Не удалось подключиться к «{}»: {}", ssid, diag))
}

fn wpa_pid_alive(pid: i32) -> bool {
    if let Ok(comm) = fs::read_to_string(format!("/proc/{}/comm", pid)) {
        comm.trim() == "wpa_supplicant" && unsafe { libc::kill(pid, 0) } == 0
    } else {
        false
    }
}

pub fn wifi_disconnect(name: &str) {
    if let Ok(pid_s) = fs::read_to_string("/tmp/wpa.pid") {
        if let Ok(pid) = pid_s.trim().parse::<i32>() {
            if wpa_pid_alive(pid) {
                unsafe {
                    libc::kill(pid, libc::SIGTERM);
                }
                // Ждём завершения прежнего демона, чтобы новый не столкнулся
                // с ним за интерфейс и control-сокет.
                for _ in 0..20 {
                    if !wpa_pid_alive(pid) {
                        break;
                    }
                    std::thread::sleep(Duration::from_millis(50));
                }
            }
        }
    }
    let _ = fs::remove_file("/tmp/wpa.pid");
    let _ = run(&["killall", "wpa_supplicant"]);
    let _ = run(&["ifconfig", name, "down"]);
}
