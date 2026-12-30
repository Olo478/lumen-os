#!/usr/bin/env python3
"""Запуск Lumen OS в QEMU (окно с экраном).

    python scripts/run_qemu.py                 # 3072 МБ ОЗУ, окно QEMU
    python scripts/run_qemu.py --mem 2048
    python scripts/run_qemu.py --headless      # без окна (для отладки, serial в staging/serial.log)

QEMU ищется в LUMEN_QEMU, затем в tools/qemu/... рядом с проектом, затем в PATH.
"""
import argparse
import glob
import os
import shutil
import subprocess
import sys

ROOT = os.path.dirname(os.path.dirname(os.path.abspath(__file__)))
TOOLS = os.environ.get("LUMEN_TOOLS") or os.path.join(os.path.dirname(ROOT), "tools")
ISO = os.path.join(ROOT, "out", "lumen-os.iso")


def find_qemu():
    env = os.environ.get("LUMEN_QEMU")
    if env and os.path.exists(env):
        return env
    pats = [
        os.path.join(TOOLS, "qemu", "*", "qemu-system-x86_64.exe"),
        os.path.join(TOOLS, "qemu", "**", "qemu-system-x86_64.exe"),
        os.path.join(TOOLS, "qemu", "qemu-system-x86_64.exe"),
    ]
    for p in pats:
        hits = glob.glob(p, recursive=True)
        if hits:
            return hits[0]
    w = shutil.which("qemu-system-x86_64")
    if w:
        return w
    return None


def main():
    ap = argparse.ArgumentParser()
    ap.add_argument("--mem", default="3072", help="ОЗУ гостя в МБ (по умолчанию 3072)")
    ap.add_argument("--smp", default="2", help="число vCPU")
    ap.add_argument("--headless", action="store_true", help="без окна, serial -> staging/serial.log")
    ap.add_argument("--monitor", default=None, help="HMP-монитор, например tcp:127.0.0.1:5555,server,nowait")
    ap.add_argument("--iso", default=ISO)
    args = ap.parse_args()

    qemu = find_qemu()
    if not qemu:
        print("QEMU не найден. Установите QEMU или задайте переменную LUMEN_QEMU.")
        sys.exit(1)
    if not os.path.exists(args.iso):
        print("Нет ISO:", args.iso, "— соберите: python scripts/build.py --cargo")
        sys.exit(1)

    cmd = [
        qemu,
        "-m", args.mem,
        "-smp", args.smp,
        "-cdrom", args.iso,
        "-boot", "d",
        "-vga", "std",
        "-rtc", "base=localtime",
        "-nic", "user,model=virtio-net-pci",
        "-no-reboot",
    ]
    if args.headless:
        serial = os.path.join(ROOT, "staging", "serial.log")
        os.makedirs(os.path.dirname(serial), exist_ok=True)
        cmd += ["-display", "none", "-serial", "file:" + serial]
    else:
        cmd += ["-serial", "none"]
    if args.monitor:
        cmd += ["-monitor", args.monitor]
    print(" ".join(cmd))
    r = subprocess.run(cmd)
    sys.exit(r.returncode)


if __name__ == "__main__":
    main()
