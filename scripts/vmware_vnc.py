#!/usr/bin/env python3
"""Снимок экрана ВМ VMware Workstation через встроенный VNC-сервер.

В .vmx должны быть включены RemoteDisplay.vnc.enabled/port/password.
    python scripts/vmware_vnc.py 127.0.0.1 5901 lumentest out.png
"""
import socket
import struct
import sys
import time

from pyDes import des as DES, ECB
from PIL import Image


def bitrev(b: int) -> int:
    r = 0
    for i in range(8):
        r = (r << 1) | ((b >> i) & 1)
    return r


def vnc_key(password: str) -> bytes:
    pw = password.encode("latin-1", "replace")[:8].ljust(8, b"\0")
    return bytes(bitrev(b) for b in pw)


def recv_exact(s: socket.socket, n: int) -> bytes:
    buf = b""
    while len(buf) < n:
        chunk = s.recv(n - len(buf))
        if not chunk:
            raise ConnectionError("VNC: соединение закрыто")
        buf += chunk
    return buf


def grab(host, port, password, out_path):
    s = socket.create_connection((host, port), timeout=10)
    s.settimeout(15)
    ver = recv_exact(s, 12)
    s.sendall(b"RFB 003.008\n")
    ntypes = recv_exact(s, 1)[0]
    if ntypes == 0:
        raise RuntimeError("VNC: сервер отказал в соединении")
    types = recv_exact(s, ntypes)
    if 2 not in types:
        raise RuntimeError(f"VNC: нет VNC-аутентификации, типы={list(types)}")
    s.sendall(bytes([2]))
    challenge = recv_exact(s, 16)
    k = DES(vnc_key(password), ECB)
    s.sendall(k.encrypt(challenge))
    res = struct.unpack(">I", recv_exact(s, 4))[0]
    if res != 0:
        raise RuntimeError("VNC: неверный пароль")
    s.sendall(bytes([1]))  # ClientInit shared
    w, h = struct.unpack(">HH", recv_exact(s, 4))
    pf = recv_exact(s, 16)
    nlen = struct.unpack(">I", recv_exact(s, 4))[0]
    recv_exact(s, nlen)
    # SetPixelFormat: 32bpp, little-endian, true colour, R=16 G=8 B=0
    s.sendall(bytes([0]) + bytes([0, 0, 0]) + struct.pack(
        ">BBBBHHHBBB", 32, 24, 0, 1, 255, 255, 255, 16, 8, 0) + bytes([0, 0, 0]))
    # SetEncodings: только Raw
    s.sendall(bytes([2, 0]) + struct.pack(">H", 1) + struct.pack(">i", 0))
    s.sendall(bytes([3, 0]) + struct.pack(">HHHH", 0, 0, w, h))
    img = Image.new("RGB", (w, h))
    px = img.load()
    while True:
        msg = recv_exact(s, 1)[0]
        if msg == 0:  # FramebufferUpdate
            recv_exact(s, 1)
            nrects = struct.unpack(">H", recv_exact(s, 2))[0]
            for _ in range(nrects):
                x, y, rw, rh = struct.unpack(">HHHH", recv_exact(s, 8))
                enc = struct.unpack(">i", recv_exact(s, 4))[0]
                if enc != 0:
                    raise RuntimeError(f"VNC: получено кодирование {enc}, ожидался Raw")
                data = recv_exact(s, rw * rh * 4)
                for yy in range(rh):
                    row = data[yy * rw * 4:(yy + 1) * rw * 4]
                    for xx in range(rw):
                        b_, g_, r_, _ = row[xx * 4:xx * 4 + 4]
                        px[x + xx, y + yy] = (r_, g_, b_)
            break
        elif msg == 2:  # Bell
            continue
        elif msg == 1:  # SetColourMapEntries
            recv_exact(s, 3)
            n = struct.unpack(">H", recv_exact(s, 2))[0]
            recv_exact(s, n * 6)
        elif msg == 3:  # ServerCutText
            recv_exact(s, 3)
            n = struct.unpack(">I", recv_exact(s, 4))[0]
            recv_exact(s, n)
        else:
            raise RuntimeError(f"VNC: неизвестное сообщение {msg}")
    s.close()
    img.save(out_path)
    return w, h


def main():
    host = sys.argv[1] if len(sys.argv) > 1 else "127.0.0.1"
    port = int(sys.argv[2]) if len(sys.argv) > 2 else 5901
    pw = sys.argv[3] if len(sys.argv) > 3 else "lumentest"
    out = sys.argv[4] if len(sys.argv) > 4 else "vmware.png"
    w, h = grab(host, port, pw, out)
    print(f"VNC screenshot {w}x{h} -> {out}")


if __name__ == "__main__":
    main()
