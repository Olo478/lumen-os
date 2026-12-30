#!/usr/bin/env python3
"""Быстрая отправка HMP-команд в монитор QEMU (без длинных задержек).

Каждый аргумент — команда; можно указать паузу после неё: "cmd@0.2".
Пример двойного клика:
    python scripts/vmact.py "mouse_move 136 -325@0.15" "mouse_button 1@0.04" "mouse_button 0@0.04" \
        "mouse_button 1@0.04" "mouse_button 0"
"""
import socket
import sys
import time

HOST = "127.0.0.1"


def main():
    port = 5555
    args = sys.argv[1:]
    s = socket.create_connection((HOST, port), timeout=3)
    time.sleep(0.15)
    s.setblocking(False)
    try:
        while s.recv(65536):
            pass
    except BlockingIOError:
        pass
    for a in args:
        wait = 0.05
        if "@" in a:
            a, w = a.rsplit("@", 1)
            try:
                wait = float(w)
            except ValueError:
                wait = 0.05
        s.sendall((a + "\n").encode())
        time.sleep(wait)
        s.setblocking(False)
        try:
            while s.recv(65536):
                pass
        except BlockingIOError:
            pass
        s.setblocking(True)
    s.close()


if __name__ == "__main__":
    main()
