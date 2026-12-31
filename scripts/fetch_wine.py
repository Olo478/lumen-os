#!/usr/bin/env python3
# -*- coding: utf-8 -*-
"""Скачивает пакеты Alpine v3.23 (x86_64), нужные для Wine и Xvfb, в tools/wine-apks/.

Запуск: python scripts/fetch_wine.py
APKINDEX берётся с dl-cdn.alpinelinux.org; уже скачанные пакеты пропускаются.
"""
import io
import os
import sys
import tarfile
import urllib.request

ROOT = os.path.dirname(os.path.dirname(os.path.abspath(__file__)))
TOOLS = os.environ.get("LUMEN_TOOLS") or os.path.join(os.path.dirname(ROOT), "tools")
OUT = os.path.join(TOOLS, "wine-apks")
BRANCH = "v3.23"
BASE = f"https://dl-cdn.alpinelinux.org/alpine/{BRANCH}"
# Эти пакеты уже есть в образе (musl/busybox/libz) — не перезаписываем.
SKIP = {"musl", "busybox", "busybox-binsh", "zlib"}
# Графический стек: Vulkan loader (libvulkan.so.1), lavapipe (программный Vulkan),
# mesa-dri-gallium + mesa-utils (glxinfo) и vulkan-tools (vulkaninfo) для проверки.
ROOTS = [
    "wine",
    "xvfb",
    "vulkan-loader",
    "mesa-vulkan-swrast",
    "mesa-dri-gallium",
    "mesa-utils",
    "vulkan-tools",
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
            b = x.split("=")[0].split(">")[0].split("<")[0].split("~")[0]
            real = prov.get(b)
            if real:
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

    # EXCLUDE: musl/busybox/zlib уже в образе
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
        url = f"{BASE}/{'community' if n in load_community(repo) else 'main'}/x86_64/{fname}"
        # репозиторий угадываем по индексу: проще пробовать community затем main
        req = urllib.request.Request(url, headers={"User-Agent": "Mozilla/5.0"})
        try:
            data = urllib.request.urlopen(req, timeout=180).read()
        except Exception:
            url = f"{BASE}/main/x86_64/{fname}"
            req = urllib.request.Request(url, headers={"User-Agent": "Mozilla/5.0"})
            try:
                data = urllib.request.urlopen(req, timeout=180).read()
            except Exception:
                url = f"{BASE}/community/x86_64/{fname}"
                req = urllib.request.Request(url, headers={"User-Agent": "Mozilla/5.0"})
                data = urllib.request.urlopen(req, timeout=180).read()
        with open(path, "wb") as f:
            f.write(data)
        total_dl += len(data)
        got += 1
        print(f"[{got}/{len(todo)}] {fname} ({len(data)/1e6:.1f} МБ)", flush=True)
    # итог
    sz = sum(os.path.getsize(os.path.join(OUT, f)) for f in os.listdir(OUT) if f.endswith(".apk"))
    print(f"Готово: {got} пакетов в {OUT}, {sz/1e6:.1f} МБ")


_comm_cache = None


def load_community(repo):
    global _comm_cache
    if _comm_cache is None:
        _comm_cache = set(load_index("community"))
    return _comm_cache


if __name__ == "__main__":
    main()
