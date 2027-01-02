#!/usr/bin/env python3
"""Сборка Lumen OS: rootfs (initramfs) + загрузочный ISO.

Использование:
    python scripts/build.py             # собрать rootfs + initramfs + ISO
    python scripts/build.py --cargo     # сначала вызвать cargo (нужен PATH с cargo)
    python scripts/build.py --no-iso    # только initramfs

Ожидаемые входы (папка tools рядом с lumen-os, переопределяется LUMEN_TOOLS):
    tools/linux-virt.apk (или tools/linux-virt-extract/boot/vmlinuz-virt)
    tools/jre.apk
    tools/minirootfs.tar.gz
    tools/syslinux/bios/core/isolinux.bin
    tools/syslinux/bios/com32/elflink/ldlinux/ldlinux.c32
    tools/xorriso/xorriso-exe-for-windows-master/xorriso.exe  (нужен только для ISO)

Результат: out/lumen-os.iso, staging/iso/boot/initramfs.cpio.gz
"""
import gzip
import hashlib
import io
import os
import shutil
import struct
import subprocess
import sys
import tarfile
import time
import zipfile

ROOT = os.path.dirname(os.path.dirname(os.path.abspath(__file__)))
TOOLS = os.environ.get("LUMEN_TOOLS") or os.path.join(os.path.dirname(ROOT), "tools")
TARGET = "x86_64-unknown-linux-musl"
BIN_DIR = os.path.join(ROOT, "target", TARGET, "release")
STAGING = os.path.join(ROOT, "staging")
ISO_ROOT = os.path.join(STAGING, "iso")
OUT_DIR = os.path.join(ROOT, "out")
OUT_ISO = os.path.join(OUT_DIR, "lumen-os.iso")

KERNEL = os.path.join(TOOLS, "linux-lts-extract", "boot", "vmlinuz-lts")
KERNEL_APK = os.path.join(TOOLS, "linux-lts.apk")
NET_DIR = os.path.join(TOOLS, "net-apks")
JRE_APK = os.path.join(TOOLS, "jre.apk")
MINIROOT = os.path.join(TOOLS, "minirootfs.tar.gz")
WINE_DIR = os.path.join(TOOLS, "wine-apks")
VMTOOLS_DIR = os.path.join(TOOLS, "vmtools-apks")
DISK_DIR = os.path.join(TOOLS, "disk-apks")
ISOLINUX_BIN = os.path.join(TOOLS, "syslinux", "bios", "core", "isolinux.bin")
LDLINUX_C32 = os.path.join(TOOLS, "syslinux", "bios", "com32", "elflink", "ldlinux", "ldlinux.c32")
GRUB_DIR = os.path.join(TOOLS, "grub")
GRUB_EFI_IMG = os.path.join(GRUB_DIR, "efi.img")
GRUB_ESP_EFI = os.path.join(GRUB_DIR, "BOOTX64-esp.efi")
XORRISO = os.path.join(TOOLS, "xorriso", "xorriso-exe-for-windows-master", "xorriso.exe")


def die(msg):
    print("ОШИБКА: " + msg)
    sys.exit(1)


# ---------------------------------------------------------------- entries ----
class Rootfs:
    """Виртуальное дерево файлов: имя -> запись."""

    def __init__(self):
        self.entries = {}

    def add_dir(self, name, mode=0o755):
        name = name.strip("/")
        if not name or name == ".":
            return
        # все родительские каталоги
        parts = name.split("/")
        for i in range(1, len(parts) + 1):
            p = "/".join(parts[:i])
            if p not in self.entries:
                self.entries[p] = {"type": "dir", "mode": mode}
            elif self.entries[p]["type"] != "dir":
                self.entries[p] = {"type": "dir", "mode": mode}

    def add_file(self, name, data, mode=0o644):
        name = name.strip("/")
        parent = name.rsplit("/", 1)[0] if "/" in name else ""
        if parent:
            self.add_dir(parent)
        self.entries[name] = {"type": "file", "data": data, "mode": mode}

    def add_symlink(self, name, target):
        name = name.strip("/")
        parent = name.rsplit("/", 1)[0] if "/" in name else ""
        if parent:
            self.add_dir(parent)
        self.entries[name] = {"type": "symlink", "target": target}

    def add_text(self, name, text, mode=0o644):
        self.add_file(name, text.encode("utf-8"), mode)


def load_tar_into(rootfs, tar_path, skip_prefixes=(".PKGINFO", ".SIGN"), only=None):
    tf = tarfile.open(tar_path, "r:gz")
    added = 0
    for m in tf.getmembers():
        name = m.name
        while name.startswith("./"):
            name = name[2:]
        if not name or name == ".":
            continue
        if skip_prefixes and name.startswith(skip_prefixes):
            continue
        if only is not None and name not in only and not any(name == p for p in only):
            continue
        if m.isdir():
            rootfs.add_dir(name, 0o755)
        elif m.isfile():
            data = tf.extractfile(m).read()
            mode = 0o755 if (m.mode & 0o111) or "/bin/" in name or name.endswith(".so") else 0o644
            if name.endswith(".so") and m.mode:
                mode = 0o755
            rootfs.add_file(name, data, mode)
            added += 1
        elif m.issym():
            rootfs.add_symlink(name, m.linkname)
        elif m.islnk():
            # жёсткая ссылка -> копия данных
            try:
                data = tf.extractfile(m.linkname).read()
                rootfs.add_file(name, data, 0o644)
                added += 1
            except Exception:
                pass
    tf.close()
    return added


# ------------------------------------------------------------ demo minecraft --
def make_demo_class():
    cp = []

    def utf8(s):
        b = s.encode("utf-8")
        cp.append(b"\x01" + struct.pack(">H", len(b)) + b)
        return len(cp)

    def cls(idx):
        cp.append(b"\x07" + struct.pack(">H", idx))
        return len(cp)

    def string(idx):
        cp.append(b"\x08" + struct.pack(">H", idx))
        return len(cp)

    def nat(a, b):
        cp.append(b"\x0c" + struct.pack(">HH", a, b))
        return len(cp)

    def methodref(c, nt):
        cp.append(b"\x0a" + struct.pack(">HH", c, nt))
        return len(cp)

    def fieldref(c, nt):
        cp.append(b"\x09" + struct.pack(">HH", c, nt))
        return len(cp)

    u_demo = utf8("DemoMain")
    c_demo = cls(u_demo)
    u_obj = utf8("java/lang/Object")
    c_obj = cls(u_obj)
    u_init = utf8("<init>")
    u_void = utf8("()V")
    u_code = utf8("Code")
    nt_obj_init = nat(u_init, u_void)
    mr_obj_init = methodref(c_obj, nt_obj_init)
    u_main = utf8("main")
    u_main_desc = utf8("([Ljava/lang/String;)V")
    u_sys = utf8("java/lang/System")
    c_sys = cls(u_sys)
    u_out = utf8("out")
    u_ps = utf8("Ljava/io/PrintStream;")
    nt_out = nat(u_out, u_ps)
    fr_out = fieldref(c_sys, nt_out)
    u_ps_cls = utf8("java/io/PrintStream")
    c_ps = cls(u_ps_cls)
    u_println = utf8("println")
    u_println_desc = utf8("(Ljava/lang/String;)V")
    nt_println = nat(u_println, u_println_desc)
    mr_println = methodref(c_ps, nt_println)
    s1 = string(utf8("Lumen OS: Java is working!"))
    s2 = string(utf8("JVM version: "))
    s3 = string(utf8("java.version"))
    u_getprop = utf8("getProperty")
    u_getprop_desc = utf8("(Ljava/lang/String;)Ljava/lang/String;")
    nt_getprop = nat(u_getprop, u_getprop_desc)
    mr_getprop = methodref(c_sys, nt_getprop)
    s4 = string(utf8("Hello from Lumen Minecraft Launcher!"))
    u_srcfile = utf8("SourceFile")
    u_srcname = utf8("DemoMain.java")

    def code_attr(code, max_stack, max_locals):
        body = struct.pack(">HHI", max_stack, max_locals, len(code)) + code
        body += struct.pack(">H", 0)  # exception table
        body += struct.pack(">H", 0)  # attributes
        return struct.pack(">HI", u_code, len(body)) + body

    # <init>
    init_code = bytes([0x2A, 0xB7, (mr_obj_init >> 8) & 0xFF, mr_obj_init & 0xFF, 0xB1])
    init_method = struct.pack(">HHHH", 0x0001, u_init, u_void, 1) + code_attr(init_code, 1, 1)

    # main
    c = bytearray()
    c += bytes([0xB2, (fr_out >> 8) & 0xFF, fr_out & 0xFF, 0x12, s1, 0xB6, (mr_println >> 8) & 0xFF, mr_println & 0xFF])
    c += bytes([0xB2, (fr_out >> 8) & 0xFF, fr_out & 0xFF, 0x12, s2, 0xB6, (mr_println >> 8) & 0xFF, mr_println & 0xFF])
    c += bytes([0xB2, (fr_out >> 8) & 0xFF, fr_out & 0xFF, 0x12, s3, 0xB8, (mr_getprop >> 8) & 0xFF, mr_getprop & 0xFF, 0xB6, (mr_println >> 8) & 0xFF, mr_println & 0xFF])
    c += bytes([0xB2, (fr_out >> 8) & 0xFF, fr_out & 0xFF, 0x12, s4, 0xB6, (mr_println >> 8) & 0xFF, mr_println & 0xFF])
    c += bytes([0xB1])
    main_method = struct.pack(">HHHH", 0x0009, u_main, u_main_desc, 1) + code_attr(bytes(c), 2, 1)

    out = bytearray()
    out += struct.pack(">IHH", 0xCAFEBABE, 0, 49)  # Java 5 class file (без StackMapTable)
    out += struct.pack(">H", len(cp) + 1)
    for e in cp:
        out += e
    out += struct.pack(">HHH", 0x0021, c_demo, c_obj)
    out += struct.pack(">H", 0)  # interfaces
    out += struct.pack(">H", 0)  # fields
    out += struct.pack(">H", 2)  # methods
    out += init_method
    out += main_method
    out += struct.pack(">H", 1)  # class attributes
    out += struct.pack(">HIH", u_srcfile, 2, u_srcname)
    return bytes(out)


def make_demo_jar():
    cls = make_demo_class()
    buf = io.BytesIO()
    with zipfile.ZipFile(buf, "w", zipfile.ZIP_DEFLATED) as z:
        z.writestr("META-INF/MANIFEST.MF", "Manifest-Version: 1.0\r\nMain-Class: DemoMain\r\n\r\n")
        z.writestr("DemoMain.class", cls)
    return buf.getvalue()


DEMO_VERSION_JSON = """{
  "id": "lumen-demo",
  "type": "release",
  "time": "2026-12-27T10:00:00+00:00",
  "releaseTime": "2026-12-27T10:00:00+00:00",
  "mainClass": "DemoMain",
  "assets": "legacy",
  "assetIndex": { "id": "legacy" },
  "libraries": []
}
"""


# --------------------------------------------------------------- content -----
WELCOME_TXT = """Добро пожаловать в Lumen OS!

Это минималистичная операционная система: ядро Linux, а весь пользовательский
интерфейс и приложения написаны на Rust.

Что попробовать:
  • Файлы — откройте папку «Документы» и дважды щёлкните по текстовому файлу
    или по index.html (откроется в Браузере).
  • Блокнот — создайте заметку и нажмите «Сохранить» (или Ctrl+S).
  • Minecraft — нажмите «Проверить» (Java), затем «Играть» (демо-версия lumen-demo).
  • Браузер — локальные страницы lumen://start, lumen://guide, lumen://compat
    и HTML-файлы; ссылки кликабельны, есть кнопка «Назад».
  • Диспетчер задач — процессы, загрузка ЦП и памяти, «Завершить процесс».
  • Совместимость — в «Загрузках» лежит демо-пакет lumen-hello_1.0.0_all.deb:
    двойной клик по нему в «Файлах» устанавливает пакет, затем «Запустить».
    Двойной клик по hello.exe на Рабочем столе покажет сведения о PE-файле
    (запуск .exe невозможен: в образе нет Wine/Windows API).

Launchpad — иконка сетки в доке; меню-логотип — слева вверху.
У окон слева три кнопки: закрыть (красная), свернуть (жёлтая), развернуть (зелёная).
Горячие клавиши Блокнота: Ctrl+N — новый, Ctrl+O — открыть, Ctrl+S — сохранить.
Раскладка РУ/EN переключается кнопкой в правом верхнем углу.
Все файлы хранятся в оперативной памяти: после перезагрузки они исчезнут.
"""

IDEAS_TXT = """Идеи для заметок

1. Поздравить команду с запуском Lumen OS.
2. Собрать список книг на зиму.
3. Проверить, как работает перенос строк в Блокноте.
"""

DOWNLOADS_TXT = """Здесь лежат загрузки.
Файлы можно открыть в Блокноте.
lumen-hello_1.0.0_all.deb — демо-пакет для центра совместимости:
двойной клик по нему в «Файлах» установит пакет, затем нажмите «Запустить».
"""

MC_README = """Каталог игры Minecraft (offline-режим).

Лаунчер ищет версии в versions/<id>/<id>.json и versions/<id>/<id>.jar.
Библиотеки — в libraries/ (структура Maven: group/artifact/version/...).
Ресурсы — в assets/.

В образе есть демо-версия lumen-demo: она проверяет, что Java-запуск работает
целиком (classpath, mainClass, аргументы), и печатает приветствие JVM.

Чтобы играть в настоящий Minecraft, поместите файлы игры в этот каталог.
Учтите: полноценному клиенту Minecraft нужны OpenGL и оконная система,
которых в минимальной framebuffer-среде нет; лаунчер при этом корректно
формирует команду, classpath и нативы и запускает Java-процесс.
"""



# ------------------------------------------------------------ demos: deb ---
import lzma
import tarfile as _tarfile


def make_demo_deb():
    """Демо-пакет .deb (ar + control.tar.xz + data.tar.xz): скрипт lumen-hello."""
    import hashlib

    def tar_xz(members):
        buf = io.BytesIO()
        with _tarfile.open(fileobj=buf, mode="w") as tf:
            for name, data, mode in members:
                ti = _tarfile.TarInfo(name)
                ti.size = len(data)
                ti.mode = mode
                ti.mtime = 1700000000
                tf.addfile(ti, io.BytesIO(data))
        return lzma.compress(buf.getvalue(), format=lzma.FORMAT_XZ, check=lzma.CHECK_CRC32)

    control = (
        "Package: lumen-hello\n"
        "Version: 1.0.0\n"
        "Architecture: all\n"
        "Maintainer: Lumen OS <demo@lumen.local>\n"
        "Section: utils\n"
        "Priority: optional\n"
        "Description: Демо-пакет Lumen OS (проверка менеджера .deb)\n"
    ).encode("utf-8")
    script = (
        "#!/bin/sh\n"
        "echo 'Привет из пакета lumen-hello (Lumen OS)!'\n"
        "echo \"Текущий каталог: $(pwd)\"\n"
        "echo \"Дата: $(date)\"\n"
        "exit 0\n"
    ).encode("utf-8")
    desktop = (
        "[Desktop Entry]\n"
        "Type=Application\n"
        "Name=Lumen Hello\n"
        "Exec=lumen-hello\n"
        "Terminal=true\n"
        "Categories=Utility;\n"
    ).encode("utf-8")
    control_tar = tar_xz([
        ("./control", control, 0o644),
        ("./md5sums", b"", 0o644),
    ])
    data_tar = tar_xz([
        ("./usr/bin/lumen-hello", script, 0o755),
        ("./usr/share/applications/lumen-hello.desktop", desktop, 0o644),
        ("./usr/share/doc/lumen-hello/copyright", b"Lumen OS demo package\n", 0o644),
    ])
    debian_binary = b"2.0\n"
    parts = [
        ("debian-binary", debian_binary),
        ("control.tar.xz", control_tar),
        ("data.tar.xz", data_tar),
    ]
    out = bytearray(b"!<arch>\n")
    for name, data in parts:
        hdr = (
            name.ljust(16)
            + "0".ljust(12)
            + "0".ljust(6)
            + "0".ljust(6)
            + "100644".ljust(8)
            + str(len(data)).ljust(10)
            + "`\n"
        ).encode("ascii")
        assert len(hdr) == 60
        out += hdr + data
        if len(data) % 2 == 1:
            out += b"\n"
    return bytes(out)


def make_demo_files():
    """Небольшая пара файлов для демонстрации: HTML-страница и info.txt."""
    html = """<!doctype html>
<html><head><title>Lumen OS — локальная страница</title></head><body>
<h1>Привет из локального HTML</h1>
<p>Эта страница открыта в Lumen Браузере по адресу <b>file:///home/user/Documents/index.html</b>.</p>
<p>Браузер рисует заголовки, абзацы, списки, цитаты, код и ссылки.</p>
<ul>
<li>Кликните ссылку ниже — откроется встроенная страница.</li>
<li>Кнопка «Назад» вернёт сюда.</li>
<li>Колесо мыши прокручивает текст.</li>
</ul>
<pre>
fn main() {
    println!("Lumen OS");
}
</pre>
<blockquote>Минималистичная система на Rust: framebuffer, evdev и собственный HTML-рендерер.</blockquote>
<p>[lumen://start|Домашняя страница] · [lumen://compat|Совместимость .deb и .exe]</p>
<p><a href="lumen://guide">Руководство по вводу</a></p>
</body></html>"""
    return html


def make_demo_exe():
    """Минимальный PE32+ (x64, GUI) с несколькими секциями — для демонстрации анализа."""
    import struct as st

    dos = bytearray(0x80)
    dos[0:2] = b"MZ"
    st.pack_into("<I", dos, 0x3C, 0x80)
    pe = bytearray()
    pe += b"PE\0\0"
    # COFF header: machine=x64, sections=2, opt size=240 (PE32+), characteristics=0x0022 (EXE, large addr)
    pe += st.pack("<HHIIIHH", 0x8664, 2, 1700000000, 0, 0, 240, 0x0022)
    # optional header PE32+ (240 байт)
    opt = bytearray()
    opt += st.pack("<HBBIII", 0x20B, 14, 0, 0x1000, 0x100, 0)       # magic, linker, sizes
    opt += st.pack("<I", 0x1000) + st.pack("<I", 0x200)             # entry, base of code
    opt += st.pack("<Q", 0x140000000)                               # image base
    opt += st.pack("<II", 0x1000, 0x200)                            # section align, file align
    opt += st.pack("<HHHHHH", 6, 0, 0, 0, 6, 0)                     # os/app versions
    opt += st.pack("<II", 0x1000, 0x200)                            # win32 version, size of image
    opt += st.pack("<I", 0x200)                                     # size of headers
    opt += st.pack("<I", 0)                                         # checksum
    opt += st.pack("<HH", 3, 0)                                     # subsystem = Windows Console (3)
    opt += st.pack("<QIIII", 0x100000, 0x1000, 0x1000, 0, 0)        # dll characteristics..loader flags
    opt += st.pack("<II", 16, 0)                                    # number of rva and sizes
    for _ in range(16):
        opt += st.pack("<II", 0, 0)
    opt = opt[:240].ljust(240, b"\0")
    pe += opt
    # 2 секции
    for name, vsz, rsz, rptr in [(b".text", 0x200, 0x200, 0x200), (b".rdata", 0x100, 0x200, 0x400)]:
        pe += name.ljust(8, b"\0") + st.pack("<IIIIIIHHI", vsz, 0x1000, rsz, rptr, 0, 0, 0, 0, 0x60000020)
    img = bytes(dos) + bytes(pe)
    img = img.ljust(0x200, b"\0") + b"\xc3" * 0x200 + b"Hello from PE demo\0".ljust(0x200, b"\0")
    return img


def build_rootfs():
    rf = Rootfs()

    # --- каркас каталогов ---
    for d in ["proc", "sys", "dev", "tmp", "run", "mnt/data", "etc", "root",
              "home/user/Documents", "home/user/Downloads", "home/user/Pictures",
              "usr/share/lumen/install", "home/user/.minecraft",
              "home/user/.minecraft/versions", "home/user/.minecraft/libraries",
              "home/user/.minecraft/assets", "bin", "usr/bin", "usr/lib", "usr/lib/jvm",
              "var/log"]:
        rf.add_dir(d)
    rf.entries["tmp"]["mode"] = 0o1777

    # --- /etc ---
    version = os.environ.get("LUMEN_VERSION", "1.2.0")
    rf.add_text("etc/os-release",
                f'NAME="Lumen OS"\nID=lumen\nVERSION="{version}"\nPRETTY_NAME="Lumen OS {version}"\n')
    rf.add_text("etc/lumen-version", version + "\n")
    wallpaper_tag = os.environ.get("LUMEN_WALLPAPER_TAG", "").strip()
    if wallpaper_tag:
        rf.add_text("etc/lumen-wallpaper-tag", wallpaper_tag + "\n")
    update_url = os.environ.get(
        "LUMEN_UPDATE_URL",
        "https://github.com/Olo478/lumen-os/releases/latest/download/lumen-update.txt",
    )
    rf.add_text(
        "etc/lumen-update.conf",
        "# Источник обновлений Lumen OS (встроен при сборке; переопределяется LUMEN_UPDATE_URL).\n"
        f"server={update_url}\n"
        "#\n"
        "# Пакеты обновлений хранятся в <диск данных или общая папка>/.lumen-update/\n"
        "# и применяются lumen-init при следующей загрузке.\n",
        0o644,
    )
    rf.add_text("etc/hostname", "lumen\n")
    rf.add_text("etc/passwd", "root:x:0:0:root:/home/user:/bin/lumen-shell\nuser:x:1000:1000:User:/home/user:/bin/lumen-shell\n")
    rf.add_text("etc/group", "root:x:0:\nuser:x:1000:\n")

    # --- бинарники Rust ---
    for src, dst, mode in [
        ("lumen-init", "init", 0o755),
        ("lumen-shell", "bin/lumen-shell", 0o755),
    ]:
        p = os.path.join(BIN_DIR, src)
        if not os.path.exists(p):
            die("не найден " + p + " — сначала соберите cargo (scripts/build.py --cargo)")
        with open(p, "rb") as f:
            rf.add_file(dst, f.read(), mode)

    # --- busybox + musl + zlib из minirootfs ---
    if not os.path.exists(MINIROOT):
        die("не найден " + MINIROOT)
    tf = tarfile.open(MINIROOT, "r:gz")
    bb = None
    for m in tf.getmembers():
        if m.name in ("./bin/busybox", "bin/busybox") and m.isfile():
            bb = tf.extractfile(m).read()
            break
    if bb is None:
        die("в minirootfs нет /bin/busybox")
    rf.add_file("bin/busybox", bb, 0o755)
    print("  rootfs: busybox", len(bb), "байт")
    for applet in ["sh", "ash", "date", "cat", "ls", "echo", "printf", "sleep", "mkdir", "rm",
                   "cp", "mv", "chmod", "env", "true", "false", "head", "tail", "grep", "uname",
                   "id", "pwd", "basename", "dirname", "tr", "wc",
                   "ping", "netstat", "hostname"]:
        rf.add_symlink("bin/" + applet, "/bin/busybox")
    for applet in ["xzcat", "unxz", "gunzip", "gzip", "tar", "ar", "awk", "sed", "ps", "top",
                   "kill", "pidof", "find", "which", "rmdir", "tee", "sort", "cut", "xz",
                   "nslookup", "sha256sum"]:
        rf.add_symlink("usr/bin/" + applet, "/bin/busybox")
    for applet in ["udhcpc", "ip", "ifconfig", "route"]:
        rf.add_symlink("sbin/" + applet, "/bin/busybox")
    tf.close()
    tf = tarfile.open(MINIROOT, "r:gz")
    want = {"lib/ld-musl-x86_64.so.1", "usr/lib/libz.so.1.3.1"}
    musl_data = {}
    for m in tf.getmembers():
        name = m.name
        while name.startswith("./"):
            name = name[2:]
        if name in want and m.isfile():
            data = tf.extractfile(m).read()
            musl_data[name] = data
            rf.add_file(name, data, 0o755)
    tf.close()
    rf.add_symlink("lib/libc.musl-x86_64.so.1", "ld-musl-x86_64.so.1")
    rf.add_symlink("usr/lib/libz.so.1", "libz.so.1.3.1")

    # --- JRE (Alpine openjdk17-jre-headless, musl) ---
    if not os.path.exists(JRE_APK):
        die("не найден " + JRE_APK)
    print("  rootfs: JRE из", os.path.basename(JRE_APK))
    n = load_tar_into(rf, JRE_APK)
    print("  rootfs: файлов JRE:", n)
    rf.add_symlink("usr/bin/java", "/usr/lib/jvm/java-17-openjdk/bin/java")
    rf.add_symlink("usr/bin/keytool", "/usr/lib/jvm/java-17-openjdk/bin/keytool")

    # --- Wine 10.19 + Xvfb (Alpine v3.23, пакеты из tools/wine-apks) ---
    if not os.path.isdir(WINE_DIR):
        die("нет " + WINE_DIR + " — запустите scripts/fetch_wine.py")
    apks = sorted(f for f in os.listdir(WINE_DIR) if f.endswith(".apk"))
    wine_files = 0
    for fn in apks:
        try:
            wine_files += load_tar_into(rf, os.path.join(WINE_DIR, fn))
        except Exception as e:
            print("  rootfs: пропущен", fn, e)
    print(f"  rootfs: Wine/Xvfb: пакетов {len(apks)}, файлов {wine_files}")

    # --- VMware Tools: vmhgfs-fuse для общих папок VMware (tools/vmtools-apks) ---
    if not os.path.isdir(VMTOOLS_DIR):
        die("нет " + VMTOOLS_DIR + " — запустите scripts/fetch_vmtools.py")
    vapks = sorted(f for f in os.listdir(VMTOOLS_DIR) if f.endswith(".apk"))
    vmtools_files = 0
    for fn in vapks:
        try:
            vmtools_files += load_tar_into(rf, os.path.join(VMTOOLS_DIR, fn))
        except Exception as e:
            print("  rootfs: пропущен", fn, e)
    print(f"  rootfs: VMware Tools (vmhgfs-fuse): пакетов {len(vapks)}, файлов {vmtools_files}")

    # --- сеть и Wi-Fi: wpa_supplicant, iw, wireless-regdb, прошивки (tools/net-apks) ---
    if not os.path.isdir(NET_DIR):
        die("нет " + NET_DIR + " — запустите scripts/fetch_net.py")
    napks = sorted(f for f in os.listdir(NET_DIR) if f.endswith(".apk"))
    net_files = 0
    for fn in napks:
        try:
            net_files += load_tar_into(rf, os.path.join(NET_DIR, fn))
        except Exception as e:
            print("  rootfs: пропущен", fn, e)
    print(f"  rootfs: сеть/Wi-Fi: пакетов {len(napks)}, файлов {net_files}")

    # --- установка на диск: e2fsprogs (mkfs.ext4), библиотеки и syslinux (extlinux) ---
    if os.path.isdir(DISK_DIR):
        dapks = sorted(f for f in os.listdir(DISK_DIR) if f.endswith(".apk"))
        dfiles = 0
        for fn in dapks:
            only = None
            if fn.startswith("syslinux-"):
                only = {"sbin/extlinux", "usr/share/syslinux/ldlinux.c32", "usr/share/syslinux/mbr.bin"}
            try:
                dfiles += load_tar_into(rf, os.path.join(DISK_DIR, fn), only=only)
            except Exception as e:
                print("  rootfs: пропущен", fn, e)
        print(f"  rootfs: установка на диск (e2fsprogs/syslinux): пакетов {len(dapks)}, файлов {dfiles}")
    else:
        print("  rootfs: ВНИМАНИЕ: нет", DISK_DIR)
    if os.path.exists(GRUB_ESP_EFI):
        with open(GRUB_ESP_EFI, "rb") as gf:
            rf.add_file("usr/share/lumen/install/BOOTX64-esp.efi", gf.read(), 0o644)
    else:
        print("  rootfs: ВНИМАНИЕ: нет", GRUB_ESP_EFI)
    rf.add_text("etc/resolv.conf", "", 0o644)
    rf.add_text(
        "usr/share/udhcpc/default.script",
        "#!/bin/sh\n"
        "# Скрипт udhcpc для Lumen OS: применяет адрес, шлюз и DNS через busybox.\n"
        "BUSYBOX=/bin/busybox\n"
        "case \"$1\" in\n"
        "  deconfig)\n"
        "    $BUSYBOX ifconfig \"$interface\" 0.0.0.0 up 2>/dev/null\n"
        "    ;;\n"
        "  bound|renew)\n"
        "    $BUSYBOX ifconfig \"$interface\" \"$ip\" netmask \"$mask\" up\n"
        "    if [ -n \"$router\" ]; then\n"
        "      $BUSYBOX route del default 2>/dev/null\n"
        "      $BUSYBOX route add default gw \"$router\" dev \"$interface\" 2>/dev/null || \\\n"
        "        $BUSYBOX route add default gw \"$router\"\n"
        "    fi\n"
        "    : > /etc/resolv.conf\n"
        "    for d in $dns; do echo \"nameserver $d\" >> /etc/resolv.conf; done\n"
        "    ;;\n"
        "esac\n"
        "exit 0\n",
        0o755,
    )
    # --- компактный набор прошивок Intel Wi-Fi (iwlwifi), см. scripts/fetch_iwlfw.py ---
    iwlfw_dir = os.path.join(TOOLS, "iwlwifi-fw")
    if os.path.isdir(iwlfw_dir):
        n_fw = 0
        for fn in sorted(os.listdir(iwlfw_dir)):
            fp = os.path.join(iwlfw_dir, fn)
            if os.path.isfile(fp):
                with open(fp, "rb") as f:
                    rf.add_file("lib/firmware/" + fn, f.read(), 0o644)
                n_fw += 1
        print(f"  rootfs: прошивки Intel Wi-Fi (iwlwifi): {n_fw}")

    # --- модули ядра (уже подготовлены prepare_modules.py) ---
    mod_dir = os.path.join(STAGING, "modules")
    if not os.path.isdir(mod_dir):
        die("нет " + mod_dir + " — запустите prepare_modules.py")
    mod_count = 0
    for dirpath, _dirs, files in os.walk(mod_dir):
        for fn in files:
            full = os.path.join(dirpath, fn)
            rel = os.path.relpath(full, mod_dir).replace("\\", "/")
            with open(full, "rb") as f:
                rf.add_file("lib/modules/" + rel, f.read(), 0o644)
            mod_count += 1
    print("  rootfs: модулей ядра:", mod_count)

    # --- файлы установленной системы: ядро, мини-initrd для загрузки с диска ---
    if os.path.exists(KERNEL):
        with open(KERNEL, "rb") as f:
            rf.add_file("usr/share/lumen/install/vmlinuz", f.read(), 0o644)
    else:
        print("  rootfs: ВНИМАНИЕ: нет ядра", KERNEL)
    boot_mods = {
        "ext4", "jbd2", "mbcache", "crc16", "crc32c", "crc32c_generic",
        "sd_mod", "scsi_mod", "scsi_common", "sr_mod", "cdrom",
        "libata", "libahci", "ahci", "ata_piix", "ata_generic", "pata_acpi",
        "virtio_blk", "virtio_pci", "virtio", "virtio_ring",
        "virtio_pci_legacy_dev", "virtio_pci_modern_dev",
        "nvme", "nvme_core", "mptspi", "mptscsih", "mptbase", "vmw_pvscsi", "vfat",
    }
    rf2 = Rootfs()
    for d in ["proc", "sys", "dev", "tmp", "newroot", "mnt", "bin"]:
        rf2.add_dir(d)
    rf2.add_file("bin/busybox", bb, 0o755)
    rf2.add_symlink("bin/sh", "/bin/busybox")
    if "lib/ld-musl-x86_64.so.1" in musl_data:
        rf2.add_file("lib/ld-musl-x86_64.so.1", musl_data["lib/ld-musl-x86_64.so.1"], 0o755)
    rf2.add_symlink("lib/libc.musl-x86_64.so.1", "ld-musl-x86_64.so.1")
    modlist = []
    order_txt = os.path.join(mod_dir, "modules.order")
    if os.path.exists(order_txt):
        for line in open(order_txt, encoding="utf-8"):
            rel = line.strip()
            if not rel:
                continue
            base = rel.rsplit("/", 1)[-1]
            if base.endswith(".ko"):
                base = base[:-3]
            if base in boot_mods:
                full = os.path.join(mod_dir, rel)
                if os.path.exists(full):
                    with open(full, "rb") as mf:
                        rf2.add_file("lib/modules/" + rel, mf.read(), 0o644)
                    modlist.append(rel)
    rf2.add_text("modules.list", "\n".join(modlist) + "\n", 0o644)
    init_sh = """#!/bin/busybox sh
/bin/busybox --install -s /bin
export PATH=/sbin:/bin:/usr/sbin:/usr/bin
mkdir -p /proc /sys /dev /newroot /tmp
mount -t proc proc /proc
mount -t sysfs sysfs /sys
mount -t devtmpfs devtmpfs /dev
for m in $(cat /modules.list); do insmod /lib/modules/$m 2>/dev/null; done
sleep 1
root=""
for x in $(cat /proc/cmdline); do
  case "$x" in root=*) root=${x#root=};; esac
done
[ -z "$root" ] && root=/dev/sda1
i=0
while [ $i -lt 60 ]; do
  if [ -b "$root" ]; then break; fi
  sleep 0.2
  i=$((i+1))
done
mount -t ext4 -o rw "$root" /newroot 2>/dev/null
if [ ! -x /newroot/init ]; then
  for d in /dev/sda1 /dev/sda2 /dev/vda1 /dev/vda2 /dev/sdb1 /dev/sdb2 /dev/nvme0n1p1 /dev/nvme0n1p2; do
    if [ -b "$d" ]; then
      umount /newroot 2>/dev/null
      mount -t ext4 -o rw "$d" /newroot 2>/dev/null && [ -x /newroot/init ] && break
    fi
  done
fi
for d in proc sys dev; do
  mkdir -p /newroot/$d 2>/dev/null
  mount --move /$d /newroot/$d 2>/dev/null
done
exec switch_root /newroot /init
"""
    rf2.add_text("init", init_sh, 0o755)
    tmp_initrd = os.path.join(STAGING, "initrd-disk.cpio.gz")
    raw_i, cnt_i = write_cpio_gz(rf2, tmp_initrd, level=6)
    with open(tmp_initrd, "rb") as f:
        rf.add_file("usr/share/lumen/install/initrd-disk.cpio.gz", f.read(), 0o644)
    print(f"  rootfs: boot initrd: {cnt_i} файлов, {raw_i/1e3:.0f} КБ -> {os.path.getsize(tmp_initrd)/1e3:.0f} КБ gz, модулей {len(modlist)}")

    # --- примеры файлов ---
    rf.add_text("home/user/Documents/welcome.txt", WELCOME_TXT)
    rf.add_text("home/user/Documents/ideas.txt", IDEAS_TXT)
    rf.add_text("home/user/Downloads/загрузки.txt", DOWNLOADS_TXT)
    rf.add_text("home/user/.minecraft/README.txt", MC_README)
    rf.add_text("home/user/.minecraft/versions/lumen-demo/lumen-demo.json", DEMO_VERSION_JSON)
    rf.add_file("home/user/.minecraft/versions/lumen-demo/lumen-demo.jar", make_demo_jar(), 0o644)
    # --- шрифты DejaVu для Wine/fontconfig ---
    fdir = os.path.join(ROOT, "assets", "fonts")
    if os.path.isdir(fdir):
        added_f = 0
        for fn in ["DejaVuSans.ttf", "DejaVuSans-Bold.ttf", "DejaVuSansMono.ttf"]:
            fp = os.path.join(fdir, fn)
            if os.path.exists(fp):
                with open(fp, "rb") as ff:
                    rf.add_file("usr/share/fonts/truetype/dejavu/" + fn, ff.read(), 0o644)
                added_f += 1
        print("  rootfs: шрифты DejaVu для Wine:", added_f)
    # --- демо-файлы для новых приложений: .deb, HTML, .exe ---
    rf.add_file("home/user/Downloads/lumen-hello_1.0.0_all.deb", make_demo_deb(), 0o644)
    rf.add_text("home/user/Documents/index.html", make_demo_files())
    rf.add_dir("home/user/Desktop", 0o755)
    rf.add_file("home/user/Desktop/hello.exe", make_demo_exe(), 0o644)
    # настоящий Windows PE из комплекта Wine — для проверки запуска через Wine
    nk = "usr/lib/wine/x86_64-windows/notepad.exe"
    if nk in rf.entries:
        rf.add_file("home/user/Desktop/notepad.exe", rf.entries[nk]["data"], 0o644)
        print("  rootfs: demo Desktop/notepad.exe добавлен")
    rf.add_dir("usr/lumen/deb", 0o755)
    rf.add_dir("usr/lumen/cap", 0o1777)
    rf.entries["usr/lumen/cap"]["mode"] = 0o1777
    # --- Lumen 3D: 3D-игра в формате .LOEF (Lumen OS Executable File) ---
    loef_path = os.path.join(ROOT, "assets", "games", "lumen3d.LOEF")
    if os.path.exists(loef_path):
        with open(loef_path, "rb") as lf:
            rf.add_file("home/user/Desktop/Lumen3D.LOEF", lf.read(), 0o644)
        rf.add_text(
            "home/user/Desktop/Lumen3D.shortcut",
            "name=Lumen 3D\ntarget=file:/home/user/Desktop/Lumen3D.LOEF\n",
            0o644,
        )
        print("  rootfs: Lumen3D.LOEF добавлен (формат .LOEF)")
    else:
        print("  rootfs: ВНИМАНИЕ: assets/games/lumen3d.LOEF не найден")

    return rf


def write_cpio_gz(rf, out_path, level=6):
    """Пишет initramfs (cpio newc) сразу в gzip-файл, не держа всё в памяти."""
    os.makedirs(os.path.dirname(out_path), exist_ok=True)
    names = sorted(rf.entries.keys())
    ino = 0
    mtime = int(time.time())
    raw_len = 0
    with open(out_path, "wb") as f:
        with gzip.GzipFile(filename="", mode="wb", fileobj=f, mtime=0, compresslevel=level) as gz:
            for name in names:
                e = rf.entries[name]
                ino += 1
                nb = name.encode("utf-8")
                if e["type"] == "dir":
                    mode = 0o040000 | 0o755
                    data = b""
                    nlink = 2
                elif e["type"] == "symlink":
                    mode = 0o120000 | 0o777
                    data = e["target"].encode("utf-8")
                    nlink = 1
                else:
                    mode = 0o100000 | e.get("mode", 0o644)
                    data = e["data"]
                    nlink = 1
                ns = len(nb) + 1  # имя с завершающим NUL
                fields = [ino, mode, 0, 0, nlink, mtime, len(data), 0, 0, 0, 0, ns, 0]
                hdr = b"070701" + b"".join(b"%08X" % f for f in fields)
                pad_name = b"\0" * ((2 - ns % 4) % 4)
                pad_data = b"\0" * ((4 - len(data) % 4) % 4)
                gz.write(hdr)
                gz.write(nb + b"\0")
                gz.write(pad_name)
                gz.write(data)
                gz.write(pad_data)
                raw_len += len(hdr) + ns + len(pad_name) + len(data) + len(pad_data)
            fields = [0, 0, 0, 0, 1, 0, 0, 0, 0, 0, 0, 11, 0]
            trailer = b"070701" + b"".join(b"%08X" % f for f in fields) + b"TRAILER!!!\0"
            pad_t = b"\0" * ((2 - 11 % 4) % 4)
            gz.write(trailer)
            gz.write(pad_t)
            raw_len += len(trailer) + len(pad_t)
    return raw_len, len(names)


KERNEL_CMDLINE = os.environ.get("LUMEN_CMDLINE", "console=tty0 loglevel=3 quiet fbcon=nodefer vt.global_cursor_default=0")

ISOLINUX_CFG = """DEFAULT lumen
PROMPT 0
TIMEOUT 15
LABEL lumen
  KERNEL /boot/vmlinuz
  APPEND initrd=/boot/initramfs.cpio.gz {cmdline}
""".replace("{cmdline}", KERNEL_CMDLINE)

GRUB_CFG = """set timeout=0
set default=0
menuentry "Lumen OS" {{
  linux /boot/vmlinuz {cmdline}
  initrd /boot/initramfs.cpio.gz
}}
""".format(cmdline=KERNEL_CMDLINE)


def build_initramfs(rf):
    os.makedirs(os.path.join(ISO_ROOT, "boot"), exist_ok=True)
    out = os.path.join(ISO_ROOT, "boot", "initramfs.cpio.gz")
    raw, count = write_cpio_gz(rf, out)
    print(f"  initramfs: {count} записей, {raw/1e6:.1f} МБ до сжатия, {os.path.getsize(out)/1e6:.1f} МБ gz")
    return out


def build_iso(initramfs, out_iso=None):
    out_iso = out_iso or OUT_ISO
    if not os.path.exists(KERNEL):
        if os.path.exists(KERNEL_APK):
            tf = tarfile.open(KERNEL_APK, "r:gz")
            for m in tf.getmembers():
                if m.name.endswith("boot/vmlinuz-lts"):
                    os.makedirs(os.path.dirname(KERNEL), exist_ok=True)
                    with open(KERNEL, "wb") as f:
                        f.write(tf.extractfile(m).read())
            tf.close()
        if not os.path.exists(KERNEL):
            die("нет ядра " + KERNEL)
    os.makedirs(os.path.join(ISO_ROOT, "boot", "isolinux"), exist_ok=True)
    shutil.copyfile(KERNEL, os.path.join(ISO_ROOT, "boot", "vmlinuz"))
    shutil.copyfile(ISOLINUX_BIN, os.path.join(ISO_ROOT, "boot", "isolinux", "isolinux.bin"))
    shutil.copyfile(LDLINUX_C32, os.path.join(ISO_ROOT, "boot", "isolinux", "ldlinux.c32"))
    with open(os.path.join(ISO_ROOT, "boot", "isolinux", "isolinux.cfg"), "w", encoding="ascii") as f:
        f.write(ISOLINUX_CFG)
    # UEFI-загрузка: El Torito EFI (FAT12 с GRUB) + /boot/grub/grub.cfg на ISO9660
    os.makedirs(os.path.join(ISO_ROOT, "boot", "grub"), exist_ok=True)
    if os.path.exists(GRUB_EFI_IMG):
        shutil.copyfile(GRUB_EFI_IMG, os.path.join(ISO_ROOT, "boot", "grub", "efi.img"))
    else:
        die("нет GRUB EFI-образа " + GRUB_EFI_IMG)
    with open(os.path.join(ISO_ROOT, "boot", "grub", "grub.cfg"), "w", encoding="ascii") as f:
        f.write(GRUB_CFG)
    # README на диске
    with open(os.path.join(ISO_ROOT, "README.txt"), "w", encoding="utf-8") as f:
        f.write("Lumen OS — минималистичная ОС на Rust.\n")
        f.write("Загрузка: BIOS/CSM (ISOLINUX) и UEFI (GRUB). В QEMU: qemu-system-x86_64 -m 1280 -cdrom lumen-os.iso\n")

    if not os.path.exists(XORRISO):
        die("нет xorriso: " + XORRISO)
    os.makedirs(os.path.dirname(out_iso) or ".", exist_ok=True)
    if os.path.exists(out_iso):
        os.remove(out_iso)
    # xorriso для Windows — Cygwin-бинарник: понимает только относительные пути
    # от текущего каталога (cwd=ROOT) или пути /cygdrive/...
    iso_rel = os.path.relpath(out_iso, ROOT).replace("\\", "/")
    root_rel = os.path.relpath(ISO_ROOT, ROOT).replace("\\", "/")
    cmd = [
        XORRISO,
        "-as", "mkisofs",
        "-o", iso_rel,
        "-V", "LUMEN_OS",
        "-J", "-R",
        "-b", "boot/isolinux/isolinux.bin",
        "-c", "boot/isolinux/boot.cat",
        "-no-emul-boot",
        "-boot-load-size", "4",
        "-boot-info-table",
        "-eltorito-alt-boot",
        "-e", "boot/grub/efi.img",
        "-no-emul-boot",
        root_rel,
    ]
    print("  xorriso:", " ".join(cmd))
    r = subprocess.run(cmd, cwd=ROOT, stdout=subprocess.PIPE, stderr=subprocess.STDOUT, text=True)
    tail = "\n".join(r.stdout.splitlines()[-8:])
    print(tail)
    if r.returncode != 0 or not os.path.exists(out_iso):
        die("xorriso завершился с ошибкой")
    h = hashlib.sha256()
    with open(out_iso, "rb") as f:
        for chunk in iter(lambda: f.read(1 << 20), b""):
            h.update(chunk)
    print(f"  ISO: {out_iso} ({os.path.getsize(out_iso)/1e6:.1f} МБ) sha256={h.hexdigest()[:16]}…")


def run_cargo():
    env = os.environ.copy()
    cargo_bin = os.path.join(os.path.expanduser("~"), ".cargo", "bin")
    env["PATH"] = cargo_bin + os.pathsep + env.get("PATH", "")
    cargo_exe = os.path.join(cargo_bin, "cargo.exe")
    if not os.path.exists(cargo_exe):
        cargo_exe = "cargo"
    cmd = [cargo_exe, "+stable-x86_64-pc-windows-gnu", "build", "--release", "--target", TARGET]
    print("  cargo:", " ".join(cmd))
    r = subprocess.run(cmd, cwd=ROOT, env=env)
    if r.returncode != 0:
        die("cargo build завершился с ошибкой")


def main():
    args = sys.argv[1:]
    print("== Lumen OS build ==")
    print("  ROOT:", ROOT)
    print("  TOOLS:", TOOLS)
    if "--cargo" in args:
        run_cargo()
    # модули ядра
    mod_dir = os.path.join(STAGING, "modules")
    if os.path.isdir(mod_dir):
        shutil.rmtree(mod_dir)
    if os.path.exists(KERNEL_APK):
        os.makedirs(mod_dir, exist_ok=True)
        r = subprocess.run([sys.executable, os.path.join(ROOT, "scripts", "prepare_modules.py"),
                            KERNEL_APK, mod_dir], stdout=subprocess.PIPE, text=True)
        print("  modules:", r.stdout.splitlines()[0] if r.stdout else "(нет вывода)")
        if r.returncode != 0:
            print(r.stdout)
            die("prepare_modules упал")
    else:
        die("нет " + KERNEL_APK)

    out_iso = OUT_ISO
    if "--out" in args:
        i = args.index("--out")
        if i + 1 >= len(args):
            die("--out требует путь к ISO")
        out_iso = os.path.abspath(args[i + 1])

    rf = build_rootfs()
    print("  rootfs: записей", len(rf.entries))
    initramfs = build_initramfs(rf)
    if "--no-iso" not in args:
        build_iso(initramfs, out_iso)
    print("== готово ==")


if __name__ == "__main__":
    main()


