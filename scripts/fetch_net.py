#!/usr/bin/env python3
# -*- coding: utf-8 -*-
"""Скачивает пакеты Alpine v3.23 (x86_64) для сети и Wi-Fi в tools/net-apks/.

Сюда входят: wpa_supplicant, iw, wireless-regdb и прошивки Wi-Fi-карт
(Realtek rtw88/rtw89/rtlwifi, Atheros ath10k/ath9k_htc). Запуск:
    python scripts/fetch_net.py
"""
import io
import os
import sys
import tarfile
import urllib.request

ROOT = os.path.dirname(os.path.dirname(os.path.abspath(__file__)))
TOOLS = os.environ.get("LUMEN_TOOLS") or os.path.join(os.path.dirname(ROOT), "tools")
OUT = os.path.join(TOOLS, "net-apks")
BRANCH = "v3.23"
BASE = f"https://dl-cdn.alpinelinux.org/alpine/{BRANCH}"
# Эти пакеты уже есть в образе (musl/busybox/libz) — не перезаписываем.
SKIP = {"musl", "busybox", "busybox-binsh", "zlib"}
ROOTS = [
    "wpa_supplicant",
    "iw",
    "wireless-regdb",
    "curl",
    "ca-certificates-bundle",
    "linux-firmware-rtw88",
    "linux-firmware-rtw89",
    "linux-firmware-rtlwifi",
    "linux-firmware-ath10k",
    "linux-firmware-ath9k_htc",
]


def load_index(repo):
    url = f"{BASE}/{repo}/x86_64/APKINDEX.tar.gz"
    req = urllib.request.Request(url, headers={"User-Agent": "Mozilla/5.0"})
    data = urllib.request.urlopen(req, timeout=120).read()
    tf = tarfile.open(fileobj=io.BytesIO(data), mode="r:gz")
    idx = tf.extractfile("APKINDEX").read().decode("utf-8", "replace")
    pkgs = {}
    for block in idx.split("\n\n"):
        if not block.strip():
            continue
        d = {}
        for line in block.splitlines():
            if ":" in line:
                k, v = line.split(":", 1)
                d[k] = v
        if "P" in d:
            d["_repo"] = repo
            pkgs[d["P"]] = d
    return pkgs


def main():
    repo = {}
    for rp in ("main", "community"):
        repo.update(load_index(rp))
    prov = {}
    for name, d in repo.items():
        prov.setdefault(name, name)
        for x in d.get("p", "").split():
            prov.setdefault(x.split("=")[0], name)

    def dep_names(name):
        out = []
        for x in repo[name].get("D", "").split():
            if x.startswith("!"):
                continue
            b = x.split("=")[0].split(">")[0].split("<")[0].split("~")[0]
            real = prov.get(b)
            if real and real not in out:
                out.append(real)
        return out

    seen = set()
    order = []

    def rec(n):
        if n in seen:
            return
        seen.add(n)
        order.append(n)
        for d in dep_names(n):
            rec(d)

    for r in ROOTS:
        if r not in repo:
            print("НЕТ пакета", r)
            sys.exit(1)
        rec(r)

    todo = [n for n in order if n not in SKIP]
    os.makedirs(OUT, exist_ok=True)
    total_dl = 0
    got = 0
    for n in sorted(todo):
        d = repo[n]
        ver = d["V"]
        fname = f"{n}-{ver}.apk"
        path = os.path.join(OUT, fname)
        if os.path.exists(path) and os.path.getsize(path) == int(d.get("S", 0)):
            got += 1
            continue
        url = f"{BASE}/{d.get('_repo', 'community')}/x86_64/{fname}"
        req = urllib.request.Request(url, headers={"User-Agent": "Mozilla/5.0"})
        data = urllib.request.urlopen(req, timeout=180).read()
        with open(path, "wb") as f:
            f.write(data)
        total_dl += len(data)
        got += 1
        print(f"[{got}/{len(todo)}] {fname} ({len(data)/1e6:.2f} МБ)", flush=True)
    sz = sum(os.path.getsize(os.path.join(OUT, f)) for f in os.listdir(OUT) if f.endswith(".apk"))
    print(f"Готово: {got} пакетов в {OUT}, {sz/1e6:.2f} МБ")


if __name__ == "__main__":
    main()
