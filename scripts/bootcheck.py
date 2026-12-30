#!/usr/bin/env python3
"""Быстрая проверка загрузки ISO в QEMU с заданными аргументами.

    python scripts/bootcheck.py [--wait 12] [--tag name] -- <доп. аргументы qemu>

Запускает QEMU с монитором на 5555 и указанными аргументами (без -cdrom/-monitor),
ждёт, делает screendump через HMP, классифицирует экран и завершает QEMU.
"""
import os
import socket
import subprocess
import sys
import time

ROOT = os.path.dirname(os.path.dirname(os.path.abspath(__file__)))
QEMU_DEFAULT = os.path.join(os.path.dirname(ROOT), "tools", "qemu", "qemu-portable-20241220", "qemu-system-x86_64.exe")
QEMU = os.environ.get("LUMEN_QEMU", QEMU_DEFAULT)
ISO = os.path.join(ROOT, "out", "lumen-os.iso")


def hmp(sock, cmd, wait=0.4):
    sock.sendall((cmd + "\n").encode())
    time.sleep(wait)
    sock.setblocking(False)
    try:
        while sock.recv(65536):
            pass
    except (BlockingIOError, ConnectionResetError):
        pass
    sock.setblocking(True)


def main():
    argv = sys.argv[1:]
    wait = 12.0
    tag = "check"
    extra = []
    i = 0
    while i < len(argv):
        if argv[i] == "--wait":
            wait = float(argv[i + 1]); i += 2
        elif argv[i] == "--tag":
            tag = argv[i + 1]; i += 2
        elif argv[i] == "--":
            extra = argv[i + 1:]; break
        else:
            i += 1

    shot = os.path.join(ROOT, "staging", f"bootcheck-{tag}.ppm")
    for f in (shot, shot[:-4] + ".png"):
        if os.path.exists(f):
            os.remove(f)
    iso_arg = os.path.join("out", "lumen-os.iso") if rel else ISO`n    cmd = [QEMU, "-cdrom", iso_arg, "-boot", "d", "-monitor", "tcp:127.0.0.1:5555,server,nowait"] + extra
    proc = subprocess.Popen(cmd, cwd=ROOT, stdout=subprocess.DEVNULL, stderr=subprocess.DEVNULL)
    time.sleep(wait)
    result = "NO_CONNECTION"
    try:
        s = socket.create_connection(("127.0.0.1", 5555), timeout=3)
        time.sleep(0.2)
        hmp(s, "screendump " + shot.replace("\\", "/"), 0.7)
        s.close()
        from PIL import Image
        im = Image.open(shot).convert("RGB")
        w, h = im.size
        px = im.load()
        # верхняя панель рабочего стола Lumen: тёмно-синий фон + акцентный логотип слева
        r, g, b = px[8, 8]
        desk_bar = (abs(r - 0x0B) < 8 and abs(g - 0x11) < 8 and abs(b - 0x1E) < 10)
        # логотип (18..36, 13..31) — акцентный синий
        lr, lg, lb = px[27, 22]
        logo = (lb > 200 and lr < 160)
        # посчитать долю белых пикселей (текст ISOLINUX)
        white = 0
        for y in range(0, h, 4):
            for x in range(0, w, 4):
                rr, gg, bb = px[x, y]
                if rr > 180 and gg > 180 and bb > 180:
                    white += 1
        if desk_bar and logo:
            result = "DESKTOP"
        elif white > 0:
            result = f"TEXT_SCREEN(white={white})"
        else:
            result = "BLACK"
        im.save(shot[:-4] + ".png")
    except Exception as e:
        result = f"ERROR: {e}"
    proc.terminate()
    try:
        proc.wait(timeout=5)
    except Exception:
        proc.kill()
    serial_info = ""`n    sl = os.path.join(ROOT, "staging", "serial.log")`n    try:`n        if os.path.exists(sl):`n            lines = [l for l in open(sl, encoding="utf-8", errors="replace").read().splitlines() if "lumen" in l]`n            serial_info = " | serial: " + (lines[-1] if lines else "no lumen lines")`n    except Exception:`n        pass`n    print(f"[{tag}] {result}{serial_info} -> {shot[:-4]}.png")


if __name__ == "__main__":
    main()

