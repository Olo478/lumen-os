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

pub fn wifi_scan(name: &str) -> Result<Vec<WifiNet>, String> {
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
    let text = String::from_utf8_lossy(&out.stdout);
    let mut nets: Vec<WifiNet> = Vec::new();
    let mut cur: Option<WifiNet> = None;
    for line in text.lines() {
        let t = line.trim();
        if t.starts_with("BSS ") {
            if let Some(n) = cur.take() {
                if !n.ssid.is_empty() {
                    nets.push(n);
                }
            }
            cur = Some(WifiNet {
                ssid: String::new(),
                signal: -100,
                secured: false,
            });
        } else if let Some(n) = cur.as_mut() {
            if let Some(rest) = t.strip_prefix("SSID:") {
                n.ssid = rest.trim().to_string();
            } else if let Some(rest) = t.strip_prefix("signal:") {
                let num = rest.trim().split_whitespace().next().unwrap_or("-100");
                n.signal = num.parse::<f32>().map(|v| v as i32).unwrap_or(-100);
            } else if t.starts_with("RSN:") || t.starts_with("WPA:") {
                n.secured = true;
            } else if t.starts_with("capability:") && t.contains("Privacy") {
                n.secured = true;
            }
        }
    }
    if let Some(n) = cur.take() {
        if !n.ssid.is_empty() {
            nets.push(n);
        }
    }
    // Убираем дубли SSID, оставляя сеть с самым сильным сигналом.
    let mut best: Vec<WifiNet> = Vec::new();
    for n in nets {
        if let Some(b) = best.iter_mut().find(|b| b.ssid == n.ssid) {
            if n.signal > b.signal {
                *b = n;
            }
        } else {
            best.push(n);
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
    let interesting = |l: &str| -> bool {
        let low = l.to_lowercase();
        l.starts_with(&prefix)
            || l.contains("CTRL-EVENT")
            || l.contains("rfkill")
            || l.contains("reason=")
            || l.contains("4-Way")
            || l.contains("nl80211: Received scan results")
            || low.contains("fail")
            || low.contains("error")
            || low.contains("no suitable network")
            || low.contains("trying to associate")
            || low.contains("associated with")
            || low.contains("authentication")
    };
    let mut v: Vec<String> = log
        .lines()
        .map(|l| l.trim())
        .filter(|l| !l.is_empty() && interesting(l))
        .map(|l| {
            if l.chars().count() > 90 {
                l.chars().take(90).collect::<String>() + "…"
            } else {
                l.to_string()
            }
        })
        .collect();
    if v.is_empty() {
        v = log
            .lines()
            .map(|l| l.trim())
            .filter(|l| !l.is_empty())
            .map(|l| {
                if l.chars().count() > 90 {
                    l.chars().take(90).collect::<String>() + "…"
                } else {
                    l.to_string()
                }
            })
            .collect();
    }
    let len = v.len();
    if len > max {
        v.split_off(len - max)
    } else {
        v
    }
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

/// Сохраняет подробный отчёт о сбое Wi‑Fi в /tmp и в доступные внешние
/// каталоги (/mnt/...: общие папки VMware, данные, флешки), чтобы его можно
/// было переслать или сфотографировать.
fn save_wifi_report(name: &str, ssid: &str, diag: &str, status: &str) -> Vec<String> {
    let mut rep = String::new();
    rep.push_str("Lumen OS - диагностика Wi-Fi\n");
    rep.push_str(&format!(
        "interface: {}\nssid: {}\nresult: {}\n\n",
        name, ssid, diag
    ));
    rep.push_str("=== wpa_cli status (последний) ===\n");
    rep.push_str(status.trim());
    rep.push_str("\n\n=== wpa.log (последние 120 строк) ===\n");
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
    let mut cfg = format!(
        "ctrl_interface={}\ncountry=RU\nap_scan=1\n\nnetwork={{\n",
        WPA_CTRL_DIR
    );
    cfg.push_str(&format!("    ssid=\"{}\"\n", wpa_escape(ssid)));
    if pass.is_empty() {
        cfg.push_str("    key_mgmt=NONE\n");
    } else {
        cfg.push_str(&format!(
            "    psk=\"{}\"\n    key_mgmt=WPA-PSK SAE\n",
            wpa_escape(pass)
        ));
    }
    cfg.push_str("}\n");
    if let Err(e) = fs::write("/tmp/wpa.conf", cfg) {
        return (false, format!("Не удалось записать конфиг wpa_supplicant: {}", e));
    }
    wifi_disconnect(name);
    let _ = run(&["ifconfig", name, "up"]);
    let _ = Command::new(IW)
        .args(["reg", "set", "RU"])
        .env("PATH", PATH_ENV)
        .output();
    std::thread::sleep(Duration::from_millis(300));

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
        let saved = save_wifi_report(name, ssid, &diag, &diag_status);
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
