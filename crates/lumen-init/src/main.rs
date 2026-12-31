//! lumen-init — PID 1 для Lumen OS.
//! Монтирует псевдо-ФС, загружает модули ядра из initramfs, ждёт framebuffer
//! и запускает графическую оболочку lumen-shell.

use std::ffi::CString;
use std::fs::{self, OpenOptions};
use std::io::Write;
use std::path::{Component, Path, PathBuf};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

fn cstr(s: &str) -> CString {
    CString::new(s).unwrap_or_else(|_| CString::new("").unwrap())
}

fn log(msg: &str) {
    if let Ok(mut f) = OpenOptions::new().write(true).open("/dev/kmsg") {
        let _ = writeln!(f, "<6>lumen: {}", msg);
    }
    let _ = writeln!(std::io::stderr(), "lumen-init: {}", msg);
}

fn mount(src: &str, target: &str, fstype: &str, flags: u64, data: &str) -> bool {
    let s = cstr(src);
    let t = cstr(target);
    let f = cstr(fstype);
    let d = cstr(data);
    let rc = unsafe {
        libc::mount(
            s.as_ptr(),
            t.as_ptr(),
            f.as_ptr(),
            flags,
            d.as_ptr() as *const libc::c_void,
        )
    };
    rc == 0
}

/// Загруженный модуль виден в /sys/module: дефисы в имени файла ядро заменяет
/// на подчёркивания (ghash-generic.ko -> ghash_generic).
fn module_loaded(rel: &str) -> bool {
    let base = rel.rsplit('/').next().unwrap_or(rel);
    let name = base.strip_suffix(".ko").unwrap_or(base).replace('-', "_");
    Path::new(&format!("/sys/module/{}", name)).exists()
}

fn load_modules() {
    load_modules_impl(false);
}

/// Догружает модули, которые пришли с пакетом обновления: load_modules() уже
/// отработал до apply_saved_updates(), поэтому загруженные пропускаем, а новые
/// (например, криптомодули ccm/ctr/aes для Wi-Fi) загружаем сейчас.
fn load_modules_after_update() {
    load_modules_impl(true);
}

fn load_modules_impl(skip_loaded: bool) {
    let order = fs::read_to_string("/lib/modules/modules.order").unwrap_or_default();
    let mut ok = 0;
    let mut fail = 0;
    let mut failed_names: Vec<String> = Vec::new();
    for line in order.lines() {
        let rel = line.trim();
        if rel.is_empty() || rel.starts_with('#') {
            continue;
        }
        if skip_loaded && module_loaded(rel) {
            continue;
        }
        let path = format!("/lib/modules/{}", rel);
        let c = cstr(&path);
        let fd = unsafe { libc::open(c.as_ptr(), libc::O_RDONLY | libc::O_CLOEXEC) };
        if fd < 0 {
            fail += 1;
            failed_names.push(format!("{} (open)", rel));
            continue;
        }
        let empty = cstr("");
        let rc = unsafe {
            libc::syscall(
                libc::SYS_finit_module,
                fd,
                empty.as_ptr(),
                0 as libc::c_int,
            )
        };
        let err = if rc != 0 {
            std::io::Error::last_os_error().raw_os_error().unwrap_or(-1)
        } else {
            0
        };
        unsafe { libc::close(fd) };
        if rc == 0 {
            ok += 1;
        } else {
            fail += 1;
            if failed_names.len() < 8 {
                let base = rel.rsplit('/').next().unwrap_or(rel);
                failed_names.push(format!("{} (errno {})", base, err));
            }
        }
    }
    if skip_loaded {
        if ok > 0 || fail > 0 {
            log(&format!(
                "modules after updates: {} ok, {} failed {}",
                ok,
                fail,
                failed_names.join(", ")
            ));
        }
    } else {
        log(&format!(
            "modules loaded: {} ok, {} failed {}",
            ok,
            fail,
            failed_names.join(", ")
        ));
    }
}

/// Если ядро не смогло открыть /dev/console (например, console=ttyS0 без
/// serial-порта), fd 0..2 остаются закрытыми. Подставляем /dev/null, чтобы
/// stdio всегда было валидным.
fn ensure_stdio() {
    for fd in 0..3 {
        if unsafe { libc::fcntl(fd, libc::F_GETFD) } == -1 {
            let nul = cstr("/dev/null");
            let f = unsafe { libc::open(nul.as_ptr(), libc::O_RDWR) };
            if f >= 0 && f != fd {
                unsafe {
                    libc::dup2(f, fd);
                    libc::close(f);
                }
            }
        }
    }
}

fn wait_for(path: &str, timeout_ms: u64) -> bool {
    let start = Instant::now();
    while start.elapsed() < Duration::from_millis(timeout_ms) {
        if Path::new(path).exists() {
            return true;
        }
        std::thread::sleep(Duration::from_millis(40));
    }
    Path::new(path).exists()
}

fn spawn_shell() -> ! {
    loop {
        let pid = unsafe { libc::fork() };
        if pid == 0 {
            // Дочерний процесс: выставляем окружение и запускаем оболочку.
            let exe = cstr("/bin/lumen-shell");
            let argv = [exe.as_ptr(), std::ptr::null()];
            let envs: Vec<CString> = vec![
                cstr("PATH=/usr/lib/jvm/java-17-openjdk/bin:/usr/bin:/bin"),
                cstr("HOME=/home/user"),
                cstr("USER=user"),
                cstr("LOGNAME=user"),
                cstr("SHELL=/bin/lumen-shell"),
                cstr("TERM=linux"),
                cstr("LANG=C.UTF-8"),
                cstr("JAVA_HOME=/usr/lib/jvm/java-17-openjdk"),
                cstr("LD_LIBRARY_PATH=/usr/lib/jvm/java-17-openjdk/lib:/usr/lib/jvm/java-17-openjdk/lib/server"),
                cstr("TZ=MSK-3"),
                cstr("TMPDIR=/tmp"),
            ];
            let mut envp: Vec<*const libc::c_char> = envs.iter().map(|c| c.as_ptr()).collect();
            envp.push(std::ptr::null());
            unsafe {
                libc::chdir(cstr("/home/user").as_ptr());
                libc::execve(exe.as_ptr(), argv.as_ptr(), envp.as_ptr());
                libc::_exit(127);
            }
        } else if pid > 0 {
            let mut status: libc::c_int = 0;
            unsafe {
                libc::waitpid(pid, &mut status, 0);
            }
            log(&format!("lumen-shell exited, status {}", status));
            std::thread::sleep(Duration::from_millis(500));
        } else {
            log("fork failed");
            std::thread::sleep(Duration::from_secs(1));
        }
    }
}

fn is_mounted(target: &str) -> bool {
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

fn is_vmware() -> bool {
    for p in [
        "/sys/class/dmi/id/sys_vendor",
        "/sys/devices/virtual/dmi/id/sys_vendor",
    ] {
        if let Ok(s) = fs::read_to_string(p) {
            if s.to_lowercase().contains("vmware") {
                return true;
            }
        }
    }
    false
}

/// Общие папки VMware (HGFS): все папки, включённые в настройках ВМ, видны
/// в /mnt/hgfs/<имя папки>. Клиент — FUSE-программа vmhgfs-fuse (open-vm-tools).
fn mount_vmware_shared_folders() {
    let _ = fs::create_dir_all("/mnt/hgfs");
    if !is_vmware() {
        return;
    }
    if !Path::new("/usr/bin/vmhgfs-fuse").exists() {
        log("hgfs: нет /usr/bin/vmhgfs-fuse — общие папки VMware недоступны");
        return;
    }
    // Модуль fuse создаёт /dev/fuse через devtmpfs — ждём его после load_modules().
    let t0 = Instant::now();
    while !Path::new("/dev/fuse").exists() && t0.elapsed() < Duration::from_millis(2000) {
        std::thread::sleep(Duration::from_millis(50));
    }
    if !Path::new("/dev/fuse").exists() {
        log("hgfs: /dev/fuse не появился — общие папки VMware недоступны");
        return;
    }
    let log_path = "/tmp/vmhgfs.log";
    let mut mounted_ok = false;
    for attempt in 1..=3 {
        let mut cmd = std::process::Command::new("/usr/bin/vmhgfs-fuse");
        cmd.args([".host:/", "/mnt/hgfs", "-o", "allow_other"])
            .env("PATH", "/usr/local/bin:/usr/bin:/bin")
            .env("HOME", "/root")
            .env("LANG", "C.UTF-8")
            .env("TMPDIR", "/tmp")
            .stdin(std::process::Stdio::null());
        match fs::File::create(log_path) {
            Ok(f) => {
                let f2 = f.try_clone().ok();
                cmd.stdout(std::process::Stdio::from(f));
                match f2 {
                    Some(f2) => {
                        cmd.stderr(std::process::Stdio::from(f2));
                    }
                    None => {
                        cmd.stderr(std::process::Stdio::null());
                    }
                }
            }
            Err(_) => {
                cmd.stdout(std::process::Stdio::null());
                cmd.stderr(std::process::Stdio::null());
            }
        }
        let mut child = match cmd.spawn() {
            Ok(c) => c,
            Err(e) => {
                log(&format!("hgfs: не удалось запустить vmhgfs-fuse: {}", e));
                return;
            }
        };
        let t1 = Instant::now();
        let mut failed = false;
        while t1.elapsed() < Duration::from_millis(3000) {
            if is_mounted("/mnt/hgfs") {
                mounted_ok = true;
                break;
            }
            if let Ok(Some(st)) = child.try_wait() {
                if !st.success() {
                    failed = true;
                    break;
                }
            }
            std::thread::sleep(Duration::from_millis(50));
        }
        if !mounted_ok {
            let _ = child.kill();
            let _ = child.wait();
        }
        let _ = failed;
        if mounted_ok {
            break;
        }
        if attempt < 3 {
            std::thread::sleep(Duration::from_millis(300));
        }
    }
    if mounted_ok {
        let count = fs::read_dir("/mnt/hgfs")
            .map(|rd| rd.flatten().count())
            .unwrap_or(0);
        log(&format!(
            "mounted VMware shared folders -> /mnt/hgfs (папок: {})",
            count
        ));
    } else {
        let tail = fs::read_to_string(log_path)
            .ok()
            .and_then(|s| {
                s.lines()
                    .filter(|l| !l.trim().is_empty())
                    .last()
                    .map(|l| l.to_string())
            })
            .unwrap_or_default();
        log(&format!(
            "hgfs: общие папки VMware не смонтированы: {}",
            tail
        ));
    }
}

fn is_wireless_iface(name: &str) -> bool {
    Path::new(&format!("/sys/class/net/{}/wireless", name)).exists()
        || Path::new(&format!("/sys/class/net/{}/phy80211", name)).exists()
}

/// Сбитые часы (например, севшая батарейка CMOS) мешают HTTPS: OpenSSL пишет
/// «certificate is not yet valid (9)». Если время раньше 2026 года, после
/// получения адреса по DHCP синхронизируем его через busybox ntpd.
fn sync_clock_if_behind() {
    let now = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs() as i64)
        .unwrap_or(0);
    if now >= 1_767_225_600 {
        return;
    }
    log("clock: время раньше 2026 года — синхронизация по NTP");
    let _ = std::process::Command::new("/bin/busybox")
        .args([
            "timeout",
            "8",
            "/bin/busybox",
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
        .env("PATH", "/usr/local/bin:/usr/bin:/bin:/sbin:/usr/sbin")
        .stdin(std::process::Stdio::null())
        .stdout(std::process::Stdio::null())
        .stderr(std::process::Stdio::null())
        .status();
    let now2 = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs() as i64)
        .unwrap_or(0);
    if now2 >= 1_767_225_600 {
        log(&format!("clock: время синхронизировано (unix {})", now2));
    } else {
        log("clock: синхронизировать время не удалось");
    }
}

/// Проводные интерфейсы при загрузке: поднимаем линк и получаем адрес по DHCP
/// через busybox udhcpc. Wi-Fi не трогаем — его настраивает приложение «Настройки».
fn setup_wired_network() {
    let _ = fs::create_dir_all("/etc");
    if !Path::new("/etc/resolv.conf").exists() {
        let _ = fs::write("/etc/resolv.conf", "");
    }
    let mut names: Vec<String> = Vec::new();
    if let Ok(rd) = fs::read_dir("/sys/class/net") {
        for e in rd.flatten() {
            let n = e.file_name().to_string_lossy().to_string();
            if n != "lo" {
                names.push(n);
            }
        }
    }
    names.sort();
    let mut wired = 0;
    let mut any_ok = false;
    for name in names {
        if is_wireless_iface(&name) {
            continue;
        }
        wired += 1;
        let _ = std::process::Command::new("/bin/busybox")
            .args(["ifconfig", &name, "up"])
            .env("PATH", "/usr/local/bin:/usr/bin:/bin:/sbin:/usr/sbin")
            .stdin(std::process::Stdio::null())
            .stdout(std::process::Stdio::null())
            .stderr(std::process::Stdio::null())
            .status();
        // Ждём появления линка: в VMware NAT он может подниматься не мгновенно.
        let carrier_path = format!("/sys/class/net/{}/carrier", name);
        let t0 = Instant::now();
        while t0.elapsed() < Duration::from_millis(3000) {
            if let Ok(v) = fs::read_to_string(&carrier_path) {
                if v.trim() == "1" {
                    break;
                }
            }
            std::thread::sleep(Duration::from_millis(100));
        }
        // До трёх попыток DHCP: служба VMnetDHCP на хосте может стартовать позже ВМ.
        let mut ok = false;
        let mut attempts = 0;
        for attempt in 1..=3 {
            attempts = attempt;
            let out = std::process::Command::new("/bin/busybox")
                .args([
                    "udhcpc",
                    "-i",
                    &name,
                    "-n",
                    "-q",
                    "-t",
                    "3",
                    "-T",
                    "1",
                    "-s",
                    "/usr/share/udhcpc/default.script",
                ])
                .env("PATH", "/usr/local/bin:/usr/bin:/bin:/sbin:/usr/sbin")
                .stdin(std::process::Stdio::null())
                .output();
            ok = out.as_ref().map(|o| o.status.success()).unwrap_or(false);
            if ok {
                break;
            }
            if attempt < 3 {
                std::thread::sleep(Duration::from_millis(1500));
            }
        }
        if ok {
            any_ok = true;
            let ip = std::process::Command::new("/bin/busybox")
                .args(["ip", "-4", "-o", "addr", "show", "dev", &name])
                .output()
                .ok()
                .map(|o| String::from_utf8_lossy(&o.stdout).trim().to_string())
                .unwrap_or_default();
            log(&format!("network: {} — DHCP, {}", name, ip));
        } else {
            log(&format!(
                "network: {} — DHCP не получен (попыток: {})",
                name, attempts
            ));
        }
    }
    if wired == 0 {
        log("network: проводных интерфейсов не найдено");
    }
    if any_ok {
        sync_clock_if_behind();
    }
}

// ------------------------------------------------ сохранённые обновления ----

fn read_trim(path: &str) -> Option<String> {
    fs::read_to_string(path)
        .ok()
        .map(|s| s.trim().to_string())
        .filter(|s| !s.is_empty())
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

fn ver_cmp(a: &str, b: &str) -> std::cmp::Ordering {
    let pa = parse_ver(a);
    let pb = parse_ver(b);
    let n = pa.len().max(pb.len());
    for i in 0..n {
        let x = *pa.get(i).unwrap_or(&0);
        let y = *pb.get(i).unwrap_or(&0);
        match x.cmp(&y) {
            std::cmp::Ordering::Equal => continue,
            other => return other,
        }
    }
    std::cmp::Ordering::Equal
}

fn collect_updates(dir: &Path, out: &mut Vec<(String, PathBuf)>) {
    let rd = match fs::read_dir(dir) {
        Ok(r) => r,
        Err(_) => return,
    };
    for e in rd.flatten() {
        let p = e.path();
        if !p.is_file() {
            continue;
        }
        let name = e.file_name().to_string_lossy().to_string();
        if name.starts_with('.') {
            continue;
        }
        let ver = if let Some(v) = name.strip_suffix(".tar.gz") {
            v.to_string()
        } else if let Some(v) = name.strip_suffix(".tgz") {
            v.to_string()
        } else {
            continue;
        };
        if !ver.is_empty() {
            out.push((ver, p));
        }
    }
}

/// Копирует файлы из распакованного пакета поверх `/`: файлы заменяются
/// атомарно через rename, каталоги создаются при необходимости.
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
            fs::copy(&path, &tmp)
                .map_err(|e| format!("копирование {}: {}", target.display(), e))?;
            if let Ok(meta) = fs::metadata(&path) {
                let _ = fs::set_permissions(&tmp, meta.permissions());
            }
            // /init — программа PID 1: даже если в пакете она пришла без +x,
            // система должна остаться загружаемой.
            if rel == Path::new("init") {
                use std::os::unix::fs::PermissionsExt;
                let _ = fs::set_permissions(&tmp, fs::Permissions::from_mode(0o755));
            }
            fs::rename(&tmp, &target)
                .map_err(|e| format!("замена {}: {}", target.display(), e))?;
            *count += 1;
        }
    }
    Ok(())
}

/// Применяет сохранённые центром обновлений пакеты (`.lumen-update/<версия>.tar.gz`
/// на диске данных или в общей папке VMware) поверх rootfs до запуска оболочки.
fn apply_saved_updates() -> bool {
    let mut pkgs: Vec<(String, PathBuf)> = Vec::new();
    collect_updates(Path::new("/mnt/data/.lumen-update"), &mut pkgs);
    if let Ok(rd) = fs::read_dir("/mnt/hgfs") {
        for e in rd.flatten() {
            let p = e.path();
            if p.is_dir() {
                collect_updates(&p.join(".lumen-update"), &mut pkgs);
            }
        }
    }
    if pkgs.is_empty() {
        return false;
    }
    pkgs.sort_by(|a, b| ver_cmp(&a.0, &b.0));
    let mut current = read_trim("/etc/lumen-version").unwrap_or_else(|| "0.0.0".to_string());
    let mut applied = 0usize;
    for (ver, pkg) in pkgs {
        if ver_cmp(&ver, &current) != std::cmp::Ordering::Greater {
            continue;
        }
        let tmp = format!("/tmp/lumen-upd-{}", ver);
        let _ = fs::remove_dir_all(&tmp);
        if fs::create_dir_all(&tmp).is_err() {
            log(&format!("updates: не удалось создать {}", tmp));
            continue;
        }
        let pkg_s = pkg.to_string_lossy().to_string();
        let out = std::process::Command::new("/bin/busybox")
            .args(["tar", "-xzf", &pkg_s, "-C", &tmp])
            .env("PATH", "/usr/local/bin:/usr/bin:/bin")
            .output();
        let ok = out.as_ref().map(|o| o.status.success()).unwrap_or(false);
        if !ok {
            let msg = out
                .as_ref()
                .map(|o| String::from_utf8_lossy(&o.stderr).trim().to_string())
                .unwrap_or_default();
            log(&format!(
                "updates: ошибка распаковки {}: {}",
                pkg.display(),
                msg
            ));
            let _ = fs::remove_dir_all(&tmp);
            continue;
        }
        let mut count = 0usize;
        match overlay_walk(Path::new(&tmp), Path::new(&tmp), Path::new("/"), &mut count) {
            Ok(()) => {
                let _ = fs::remove_dir_all(&tmp);
                current = read_trim("/etc/lumen-version").unwrap_or_else(|| ver.clone());
                applied += 1;
                log(&format!(
                    "updates: применено обновление {} ({} файлов) из {}",
                    ver,
                    count,
                    pkg.display()
                ));
            }
            Err(e) => {
                let _ = fs::remove_dir_all(&tmp);
                log(&format!("updates: ошибка установки {}: {}", ver, e));
            }
        }
    }
    if applied > 0 {
        log(&format!("updates: всего применено обновлений: {}", applied));
    }
    applied > 0
}

fn main() {
    // Псевдо-файловые системы.
    mount("proc", "/proc", "proc", 0, "");
    mount("sysfs", "/sys", "sysfs", 0, "");
    mount("devtmpfs", "/dev", "devtmpfs", 0, "");
    let _ = fs::create_dir_all("/tmp");
    mount("tmpfs", "/tmp", "tmpfs", 0, "mode=1777");
    let _ = fs::create_dir_all("/run");
    mount("tmpfs", "/run", "tmpfs", 0, "mode=0755");
    let _ = fs::create_dir_all("/dev/shm");
    mount("tmpfs", "/dev/shm", "tmpfs", 0, "mode=1777");
    let _ = fs::create_dir_all("/dev/pts");
    mount("devpts", "/dev/pts", "devpts", 0, "mode=0620");
    let _ = fs::create_dir_all("/mnt/data");

    ensure_stdio();
    log("Lumen OS init starting (PID 1)");

    load_modules();

    if wait_for("/dev/fb0", 6000) {
        log("framebuffer /dev/fb0 ready");
    } else {
        log("WARNING: /dev/fb0 did not appear");
    }
    let _ = wait_for("/dev/input/event0", 2500);

    unsafe {
        libc::sethostname(cstr("lumen").as_ptr(), 5);
    }

    // Необязательный диск данных (FAT): QEMU -drive file=fat:rw:shared,if=virtio
    if Path::new("/dev/vda").exists() && mount("/dev/vda", "/mnt/data", "vfat", 0, "utf8=1") {
        log("mounted /dev/vda -> /mnt/data");
    }

    // Общие папки VMware (все папки из настроек ВМ) -> /mnt/hgfs
    mount_vmware_shared_folders();

    // Сохранённые центром обновлений пакеты (диск данных / общие папки)
    if apply_saved_updates() {
        load_modules_after_update();
    }

    // Проводная сеть: DHCP на всех проводных интерфейсах
    setup_wired_network();

    spawn_shell();
}
