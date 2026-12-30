#!/usr/bin/env python3
"""Управление QEMU через HMP-монитор (TCP 127.0.0.1:5555).

Примеры:
    python scripts/vmctl.py "screendump C:/temp/shot.ppm"
    python scripts/vmctl.py "mouse_move 100 50" "mouse_button 1"
    python scripts/vmctl.py --shot out/screen.ppm "screendump out/screen.ppm"
"""
import os
import socket
import sys
import time

HOST = "127.0.0.1"
PORT = int(os.environ.get("LUMEN_MON_PORT", "5555"))


def connect(retries=40, delay=0.25):
    last = None
    for _ in range(retries):
        try:
            s = socket.create_connection((HOST, PORT), timeout=3)
            return s
        except OSError as e:
            last = e
            time.sleep(delay)
    raise last


def read_some(s, wait=0.35):
    time.sleep(wait)
    s.setblocking(False)
    out = b""
    try:
        while True:
            chunk = s.recv(65536)
            if not chunk:
                break
            out += chunk
    except BlockingIOError:
        pass
    s.setblocking(True)
    return out.decode("utf-8", "replace")


def run_cmd(s, text, wait=0.35):
    s.sendall((text + "\n").encode())
    return read_some(s, wait)


def ppm_to_png(ppm_path, png_path):
    try:
        from PIL import Image
    except Exception as e:
        print("PIL недоступен:", e)
        return False
    img = Image.open(ppm_path)
    img.save(png_path)
    return True


def main():
    args = sys.argv[1:]
    if not args:
        print("usage: vmctl.py <hmp command> ...")
        return
    s = connect()
    read_some(s, 0.3)  # приветствие
    for a in args:
        if a.endswith(".ppm"):
            p = os.path.abspath(a)
            resp = run_cmd(s, "screendump " + p.replace("\\", "/"), 0.6)
            print(resp.strip()[:300])
            png = p[:-4] + ".png"
            if ppm_to_png(p, png):
                print("PNG:", png)
        else:
            resp = run_cmd(s, a, 0.35)
            print(resp.strip()[:300])
    s.close()


if __name__ == "__main__":
    main()
