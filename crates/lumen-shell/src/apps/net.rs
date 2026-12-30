//! Сетевые операции Lumen OS: состояние интерфейсов, DHCP/статика (busybox),
//! а также Wi‑Fi через iw/wpa_supplicant.

use std::fs;
use std::net::Ipv4Addr;
use std::path::Path;
use std::process::{Command, Stdio};
use std::time::Duration;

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
pub fn ping_host(host: &str) -> bool {
    let host = host.trim();
    if host.is_empty() {
        return false;
    }
    run(&["ping", "-c", "1", "-W", "2", host]).0
}

/// Проверка связи: шлюз (если задан) и внешний адрес 1.1.1.1.
pub fn check_internet(gw: &str) -> (bool, String) {
    let mut s = String::new();
    let mut any = false;
    if !gw.trim().is_empty() {
        let ok = ping_host(gw);
        s.push_str(&format!(
            "шлюз {} — {}; ",
            gw.trim(),
            if ok { "доступен" } else { "не отвечает" }
        ));
        any = any || ok;
    }
    let ok = ping_host("1.1.1.1");
    s.push_str(&format!(
        "интернет 1.1.1.1 — {}",
        if ok { "доступен" } else { "не отвечает" }
    ));
    any = any || ok;
    (any, s)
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
    /// RSN: есть WPA2-PSK (PSK/PSK-SHA256).
    has_psk: bool,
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
                        "PSK" | "PSK-SHA256" => n.has_psk = true,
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
                || low.contains("fail")
                || low.contains("error"))
    };
    let clip = |l: &str| -> String {
        if l.chars().count() <= 90 {
            return l.to_string();
        }
        // Длинную строку обрезаем так, чтобы не потерять «reason=…» в конце
        // (например, CTRL-EVENT-SSID-TEMP-DISABLED … reason=WRONG_KEY).
        if let Some(pos) = l.find("reason=") {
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
) -> Vec<String> {
    let mut rep = String::new();
    rep.push_str("Lumen OS - диагностика Wi-Fi\n");
    rep.push_str(&format!(
        "interface: {}\nssid: {}\nresult: {}\nскан: {}\n\n",
        name, ssid, diag, scan_note
    ));
    rep.push_str("=== wpa_cli status (последний) ===\n");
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
    // так мы узнаём частоту (scan_freq) и BSSID выбранной сети.
    wifi_disconnect(name);
    let _ = run(&["ifconfig", name, "up"]);
    let _ = Command::new(IW)
        .args(["reg", "set", "RU"])
        .env("PATH", PATH_ENV)
        .output();
    std::thread::sleep(Duration::from_millis(300));

    let target_bytes = ssid.as_bytes().to_vec();
    let mut found: Option<WifiBss> = None;
    let mut scan_err = String::new();
    match iw_scan_bss(name) {
        Ok(list) => {
            for b in list {
                // SSID из iw scan может быть экранирован (\xNN — кириллица и
                // т. п.); сверяем и байты, и декодированную строку.
                if b.ssid_bytes == target_bytes || b.ssid == ssid {
                    if found
                        .as_ref()
                        .map(|f: &WifiBss| b.signal > f.signal)
                        .unwrap_or(true)
                    {
                        found = Some(b);
                    }
                }
            }
        }
        Err(e) => scan_err = e,
    }
    let scan_note = if let Some(b) = &found {
        format!(
            "сеть найдена: {} МГц, {} дБм, bssid {}",
            b.freq, b.signal, b.bssid
        )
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

    let mut cfg = format!(
        "ctrl_interface={}\ncountry=RU\nap_scan=1\n\nnetwork={{\n",
        WPA_CTRL_DIR
    );
    // ssid в hex — не зависит от экранирования кавычек и не-ASCII символов.
    cfg.push_str(&format!("    ssid={}\n", ssid_hex));
    if pass.is_empty() {
        cfg.push_str("    key_mgmt=NONE\n");
    } else {
        // Тип защиты берём из RSN-сведений найденной сети: для WPA3-SAE нужен
        // key_mgmt=SAE и обязательный PMF (ieee80211w=2), для WPA2 — WPA-PSK.
        let (km, pmf): (&str, Option<u8>) = match &found {
            Some(b) if b.has_sae && !b.has_psk => ("SAE", Some(2)),
            Some(b) if b.has_psk => ("WPA-PSK", None),
            Some(b) if b.has_sae => ("WPA-PSK SAE", Some(2)),
            Some(_) => ("WPA-PSK SAE", None),
            None => ("WPA-PSK SAE", Some(1)),
        };
        cfg.push_str(&format!(
            "    psk=\"{}\"\n    key_mgmt={}\n",
            wpa_escape(pass), km
        ));
        if let Some(m) = pmf {
            cfg.push_str(&format!("    ieee80211w={}\n", m));
        }
    }
    // scan_ssid=1 — искать и скрытые сети (probe-запросы с нужным SSID).
    cfg.push_str("    scan_ssid=1\n");
    if let Some(b) = &found {
        if b.freq > 0 {
            cfg.push_str(&format!("    scan_freq={}\n", b.freq));
        }
        if !b.bssid.is_empty() {
            cfg.push_str(&format!("    bssid={}\n", b.bssid));
        }
    }
    cfg.push_str("}\n");
    if let Err(e) = fs::write("/tmp/wpa.conf", cfg) {
        return (false, format!("Не удалось записать конфиг wpa_supplicant: {}", e));
    }

    // В сборке wpa_supplicant без CONFIG_DEBUG_FILE нет опции -f, поэтому
    // запускаем его в фоне (без -B) и перенаправляем stdout/stderr в /tmp/wpa.log.
    let log_file = match fs::File::create("/tmp/wpa.log") {
        Ok(f) => f,
        Err(e) => return (false, format!("не удалось создать /tmp/wpa.log: {}", e)),
    };
    let log_err = match log_file.try_clone() {
        Ok(f) => f,
        Err(e) => return (false, format!("не удалось открыть лог wpa_supplicant: {}", e)),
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
        Err(e) => return (false, format!("wpa_supplicant не запустился: {}", e)),
    };
    let _ = fs::write("/tmp/wpa.pid", format!("{}\n", child.id()));
    // Ждём ассоциации до 30 секунд (запас для 5 ГГц и медленных сканов): состояние спрашиваем у wpa_cli
    // (не зависит от буферизации лог-файла), плюс проверяем сам лог.
    let mut connected = false;
    let mut last_status = String::new();
    let mut exited: Option<std::process::ExitStatus> = None;
    let mut exited_early = false;
    for _ in 0..60 {
        std::thread::sleep(Duration::from_millis(500));
        last_status = wpa_status(name);
        if last_status.contains("wpa_state=COMPLETED") {
            connected = true;
            break;
        }
        let log = read_lossy("/tmp/wpa.log");
        if log.contains("CTRL-EVENT-CONNECTED") {
            connected = true;
            break;
        }
        if let Ok(Some(st)) = child.try_wait() {
            exited = Some(st);
            exited_early = true;
            break;
        }
    }
    if !connected && !exited_early {
        last_status = wpa_status(name);
        if last_status.contains("wpa_state=COMPLETED") {
            connected = true;
        }
    }
    if !connected {
        let diag_status = last_status.clone();
        // Снимок scan_results от wpa_supplicant, пока демон ещё жив.
        let mut wpa_scan_txt = String::new();
        if !exited_early {
            wpa_scan_txt = cmd_text(
                WPA_CLI,
                &["-i", name, "-p", WPA_CTRL_DIR, "scan_results"],
            );
        }
        // Если демон ещё жив — останавливаем его (SIGTERM, затем SIGKILL),
        // чтобы стек stdio сбросил лог на диск. Это не аварийное завершение,
        // поэтому не пишем «wpa_supplicant завершился (код 0)».
        if !exited_early {
            unsafe {
                libc::kill(child.id() as i32, libc::SIGTERM);
            }
            for _ in 0..10 {
                if let Ok(Some(st)) = child.try_wait() {
                    exited = Some(st);
                    break;
                }
                std::thread::sleep(Duration::from_millis(100));
            }
            if exited.is_none() {
                let _ = child.kill();
                if let Ok(st) = child.wait() {
                    exited = Some(st);
                }
            }
        }
        let log = read_lossy("/tmp/wpa.log");
        let mut parts: Vec<String> = Vec::new();
        if exited_early {
            let code = exited
                .as_ref()
                .and_then(|st| st.code())
                .map(|c| c.to_string())
                .unwrap_or_else(|| "signal".to_string());
            parts.push(format!("wpa_supplicant завершился (код {})", code));
        } else {
            parts.push("за 30 с соединение не установлено".to_string());
        }
        if let Some(l) = diag_status.lines().find(|l| l.starts_with("wpa_state=")) {
            parts.push(l.trim().to_string());
        } else if !diag_status.trim().is_empty()
            && !diag_status.starts_with("Failed to connect to non-global")
        {
            if let Some(l) = diag_status.lines().last() {
                let t = l.trim();
                if !t.is_empty() {
                    parts.push(t.to_string());
                }
            }
        }
        let tail = wifi_log_tail(&log, name, 2);
        if !tail.is_empty() {
            parts.push(tail.join(" | "));
        }
        let mut diag = parts.join("; ");
        if diag.chars().count() > 240 {
            diag = diag.chars().take(240).collect::<String>() + "…";
        }
        let saved = save_wifi_report(name, ssid, &diag, &diag_status, &scan_note, &wpa_scan_txt);
        if let Some(p) = saved.first() {
            diag.push_str(&format!(" [отчёт: {}]", p));
        }
        wifi_disconnect(name);
        return (
            false,
            format!("Не удалось подключиться к «{}»: {}", ssid, diag),
        );
    }
    // Соединение установлено: демон продолжает работать, забираем его в
    // фоновый поток, чтобы процесс не остался зомби при выходе.
    std::thread::spawn(move || {
        let _ = child.wait();
    });
    let (ok, out) = run_udhcpc(name);
    if ok {
        let iface = read_iface(name);
        (true, format!("Wi-Fi «{}» подключена, IP {}", ssid, iface.ip))
    } else {
        (
            false,
            format!(
                "Wi-Fi «{}»: сеть найдена, но DHCP не выдал адрес ({})",
                ssid,
                tail_line(&out)
            ),
        )
    }
}

pub fn wifi_disconnect(name: &str) {
    if let Ok(pid_s) = fs::read_to_string("/tmp/wpa.pid") {
        if let Ok(pid) = pid_s.trim().parse::<i32>() {
            unsafe {
                libc::kill(pid, libc::SIGTERM);
            }
        }
    }
    let _ = fs::remove_file("/tmp/wpa.pid");
    let _ = run(&["killall", "wpa_supplicant"]);
    let _ = run(&["ifconfig", name, "down"]);
}
