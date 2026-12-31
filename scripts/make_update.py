# -*- coding: utf-8 -*-
"""Сборка пакета обновления Lumen OS и манифеста lumen-update.txt.

Пример:
  python scripts/make_update.py --version 1.2.1 --date 2026-12-29 \
      --title "Обновление 1.2.1" --notes "Первое изменение|Второе изменение" \
      --src update-root \
      --base-url "https://github.com/OWNER/REPO/releases/download/v1.2.1" \
      --out-dir dist

Каталог --src содержит файлы будущего rootfs (например, etc/lumen-version,
home/user/Documents/new.txt). Пакет: dist/lumen-update-<версия>.tar.gz с путями
относительно корня; манифест: dist/lumen-update.txt.

Манифест — обычный текст key=value:
  version=1.2.1
  date=2026-12-29
  title=Обновление 1.2.1
  size=<байт>
  sha256=<sha256 пакета>
  url=<base-url>/lumen-update-1.2.1.tar.gz   (или относительный путь)
  notes=Строка 1|Строка 2|...
"""
import argparse
import hashlib
import os
import tarfile


def main():
    ap = argparse.ArgumentParser(description="Пакет обновления и манифест Lumen OS")
    ap.add_argument("--version", required=True, help="версия обновления, например 1.2.1")
    ap.add_argument("--date", default="", help="дата выпуска (текст)")
    ap.add_argument("--title", default="", help="название обновления")
    ap.add_argument("--notes", default="", help="заметки: строки через |")
    ap.add_argument("--src", required=True, help="каталог с файлами оверлея (rootfs)")
    ap.add_argument("--base-url", required=True, help="URL каталога, где будет лежать пакет")
    ap.add_argument("--out-dir", default="dist", help="куда сохранить пакет и манифест")
    ap.add_argument("--file-name", default="", help="имя пакета (по умолчанию lumen-update-<версия>.tar.gz)")
    ap.add_argument("--exec", default="", help="файлы, которым нужны права 755 (через запятую, пути относительно корня)")
    args = ap.parse_args()

    src = os.path.abspath(args.src)
    if not os.path.isdir(src):
        raise SystemExit("нет каталога --src: " + src)
    os.makedirs(args.out_dir, exist_ok=True)
    fname = args.file_name or f"lumen-update-{args.version}.tar.gz"
    pkg = os.path.join(args.out_dir, fname)

    exec_names = {x.strip().strip("/") for x in args.exec.split(",") if x.strip()}
    entries = []
    for dirpath, dirs, files in os.walk(src):
        dirs.sort()
        files.sort()
        for d in dirs:
            full = os.path.join(dirpath, d)
            entries.append((full, os.path.relpath(full, src).replace("\\", "/")))
        for f in files:
            full = os.path.join(dirpath, f)
            entries.append((full, os.path.relpath(full, src).replace("\\", "/")))

    with tarfile.open(pkg, "w:gz") as tf:
        for full, rel in entries:
            ti = tf.gettarinfo(full, arcname=rel)
            ti.uid = 0
            ti.gid = 0
            ti.uname = "root"
            ti.gname = "root"
            if os.path.isdir(full):
                ti.mode = 0o755
            elif rel in exec_names or rel == "init" or rel.startswith("bin/"):
                ti.mode = 0o755
            else:
                ti.mode = 0o644
            if os.path.isdir(full):
                tf.addfile(ti)
            else:
                with open(full, "rb") as f:
                    tf.addfile(ti, f)

    with open(pkg, "rb") as f:
        data = f.read()
    sha = hashlib.sha256(data).hexdigest()
    url = args.base_url.rstrip("/") + "/" + fname
    lines = [
        f"version={args.version}",
        f"date={args.date}",
        f"title={args.title or ('Обновление ' + args.version)}",
        f"size={len(data)}",
        f"sha256={sha}",
        f"url={url}",
        f"notes={args.notes}",
    ]
    manifest = os.path.join(args.out_dir, "lumen-update.txt")
    with open(manifest, "w", encoding="utf-8", newline="\n") as f:
        f.write("\n".join(lines) + "\n")

    print("пакет:    ", pkg, len(data), "байт")
    print("sha256:   ", sha)
    print("url:      ", url)
    print("манифест: ", manifest)


if __name__ == "__main__":
    main()
