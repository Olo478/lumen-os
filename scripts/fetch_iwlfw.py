#!/usr/bin/env python3
# -*- coding: utf-8 -*-
"""Готовит компактный набор прошивок Intel Wi‑Fi (iwlwifi) в tools/iwlwifi-fw/.

Берёт список файлов прошивок из modinfo модуля iwlwifi (linux-lts.apk) и
извлекает подходящие файлы (включая .zst) из linux-firmware-intel.apk
(скачивает его при необходимости). Для каждого семейства выбирается одна
(самая новая из запрошенных модулем) версия — ~7–8 МБ вместо ~80 МБ всех версий.
"""
import gzip
import io
import os
import sys
import tarfile
import urllib.request

ROOT = os.path.dirname(os.path.dirname(os.path.abspath(__file__)))
TOOLS = os.environ.get("LUMEN_TOOLS") or os.path.join(os.path.dirname(ROOT), "tools")
LTS_APK = os.path.join(TOOLS, "linux-lts.apk")
INTEL_APK = os.path.join(TOOLS, "linux-firmware-intel.apk")
OUT = os.path.join(TOOLS, "iwlwifi-fw")
BRANCH = "v3.23"
INTEL_URL = (
    f"https://dl-cdn.alpinelinux.org/alpine/{BRANCH}/main/x86_64/"
    "linux-firmware-intel-20251125-r1.apk"
)


def ensure_intel_apk():
    if os.path.exists(INTEL_APK):
        return
    # Узнаём точное имя пакета из APKINDEX, если захардкоженное не подошло.
    urls = [INTEL_URL]
    try:
        idx_url = f"https://dl-cdn.alpinelinux.org/alpine/{BRANCH}/main/x86_64/APKINDEX.tar.gz"
        req = urllib.request.Request(idx_url, headers={"User-Agent": "Mozilla/5.0"})
        data = urllib.request.urlopen(req, timeout=120).read()
        tf = tarfile.open(fileobj=io.BytesIO(data), mode="r:gz")
        idx = tf.extractfile("APKINDEX").read().decode("utf-8", "replace")
        for block in idx.split("\n\n"):
            d = {}
            for line in block.splitlines():
                if ":" in line:
                    k, v = line.split(":", 1)
                    d[k] = v
            if d.get("P") == "linux-firmware-intel":
                fn = f"linux-firmware-intel-{d['V']}.apk"
                urls.insert(
                    0,
                    f"https://dl-cdn.alpinelinux.org/alpine/{BRANCH}/main/x86_64/{fn}",
                )
                break
    except Exception as e:
        print("APKINDEX недоступен, пробую известный URL:", e)
    last = None
    for url in urls:
        try:
            print("Скачиваю", url)
            req = urllib.request.Request(url, headers={"User-Agent": "Mozilla/5.0"})
            data = urllib.request.urlopen(req, timeout=300).read()
            with open(INTEL_APK, "wb") as f:
                f.write(data)
            print(f"  {len(data)/1e6:.1f} МБ")
            return
        except Exception as e:
            last = e
    print("Не удалось скачать linux-firmware-intel:", last)
    sys.exit(1)


def main():
    if not os.path.exists(LTS_APK):
        print("нет", LTS_APK)
        sys.exit(1)
    lt = tarfile.open(LTS_APK, "r:gz")
    mod_name = None
    for n in lt.getnames():
        if n.endswith("/iwlwifi.ko.gz"):
            mod_name = n
            break
    if not mod_name:
        print("в linux-lts.apk не найден iwlwifi.ko.gz")
        sys.exit(1)
    data = gzip.decompress(lt.extractfile(mod_name).read())
    fws = []
    for part in data.split(b"\0"):
        if part.startswith(b"firmware="):
            fws.append(part.decode("utf-8", "replace").split("=", 1)[1])

    ensure_intel_apk()
    ft = tarfile.open(INTEL_APK, "r:gz")
    files = {}
    for m in ft.getmembers():
        if m.isfile() and "iwlwifi" in m.name.lower():
            files[m.name.split("/")[-1]] = m

    os.makedirs(OUT, exist_ok=True)
    picked = {}
    for name in fws:
        for cand in (name, name + ".zst"):
            if cand in files and cand not in picked:
                picked[cand] = files[cand]
                break
    total = 0
    for cand in sorted(picked):
        m = picked[cand]
        blob = ft.extractfile(m).read()
        with open(os.path.join(OUT, cand), "wb") as f:
            f.write(blob)
        total += len(blob)
    print(
        f"Готово: {len(picked)} прошивок Intel Wi‑Fi в {OUT}, {total/1e6:.2f} МБ "
        f"(из {len(fws)} записей modinfo)"
    )


if __name__ == "__main__":
    main()
