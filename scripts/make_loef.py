# -*- coding: utf-8 -*-
"""Упаковка исполняемого файла в .LOEF (Lumen OS Executable File).

Формат .LOEF v1 (little-endian):
  0..4   "LOEF"            сигнатура
  4..6   u16 version = 1
  6..8   u16 flags = 1     (бит 0 — ELF64 x86_64)
  8..12  u32 manifest_off
 12..16  u32 manifest_len
 16..20  u32 payload_off
 20..24  u32 payload_len
 24..28  u32 manifest_crc32 (CRC-32 IEEE / zlib)
 28..60  sha256(payload)[32]
 60..64  u32 header_crc32   (CRC-32 байтов 0..60)
Манифест — UTF-8 key=value (name, version, description, author).
Полезная нагрузка — статический ELF64 x86_64 (musl).

Пример:
  python scripts/make_loef.py --elf build/lumen3d --name "Lumen 3D" \
      --version 1.0 --description "Простая 3D-игра" --out Lumen3D.LOEF
"""
import argparse
import hashlib
import struct
import sys
import zlib

LOEF_MAGIC = b"LOEF"
LOEF_VERSION = 1
LOEF_FLAG_ELF64 = 1
HEADER_LEN = 64


def build_manifest(name, version, description, author):
    lines = [
        f"name={name}",
        f"version={version}",
        f"description={description}",
    ]
    if author:
        lines.append(f"author={author}")
    return ("\n".join(lines) + "\n").encode("utf-8")


def pack(elf_bytes, manifest):
    if len(elf_bytes) < 64 or elf_bytes[:4] != b"\x7fELF":
        raise SystemExit("ошибка: --elf не является ELF-файлом")
    if elf_bytes[4] != 2 or elf_bytes[5] != 1:
        raise SystemExit("ошибка: нужен 64-битный little-endian ELF")
    e_type = struct.unpack_from("<H", elf_bytes, 16)[0]
    e_machine = struct.unpack_from("<H", elf_bytes, 18)[0]
    if e_type not in (2, 3):
        raise SystemExit(f"ошибка: ELF не исполняемый (e_type={e_type})")
    if e_machine != 62:
        raise SystemExit(f"ошибка: ELF не для x86_64 (e_machine={e_machine})")
    m_off = HEADER_LEN
    p_off = (HEADER_LEN + len(manifest) + 15) & ~15
    sha = hashlib.sha256(elf_bytes).digest()
    m_crc = zlib.crc32(manifest) & 0xFFFFFFFF
    head = struct.pack(
        "<4sHHIIIII32sI",
        LOEF_MAGIC,
        LOEF_VERSION,
        LOEF_FLAG_ELF64,
        m_off,
        len(manifest),
        p_off,
        len(elf_bytes),
        m_crc,
        sha,
        0,
    )
    assert len(head) == HEADER_LEN
    head_crc = zlib.crc32(head[:60]) & 0xFFFFFFFF
    header = head[:60] + struct.pack("<I", head_crc)
    pad = b"\x00" * (p_off - HEADER_LEN - len(manifest))
    return header + manifest + pad + elf_bytes


def read_loef(path):
    data = open(path, "rb").read()
    if len(data) < HEADER_LEN or data[:4] != LOEF_MAGIC:
        raise SystemExit("не LOEF-файл")
    (magic, version, flags, m_off, m_len, p_off, p_len, m_crc, sha, h_crc) = struct.unpack_from(
        "<4sHHIIIII32sI", data, 0
    )
    if zlib.crc32(data[:60]) & 0xFFFFFFFF != h_crc:
        raise SystemExit("повреждён заголовок")
    manifest = data[m_off:m_off + m_len]
    if zlib.crc32(manifest) & 0xFFFFFFFF != m_crc:
        raise SystemExit("повреждён манифест")
    payload = data[p_off:p_off + p_len]
    if hashlib.sha256(payload).digest() != sha:
        raise SystemExit("SHA-256 не совпадает")
    return {
        "version": version,
        "flags": flags,
        "manifest": manifest.decode("utf-8"),
        "payload_len": p_len,
        "sha256": sha.hex(),
        "file_size": len(data),
    }


def main():
    ap = argparse.ArgumentParser(description="Упаковка .LOEF (Lumen OS Executable File)")
    ap.add_argument("--elf", help="исполняемый файл ELF64 x86_64")
    ap.add_argument("--name", default="Lumen OS Executable")
    ap.add_argument("--version", default="1.0")
    ap.add_argument("--description", default="")
    ap.add_argument("--author", default="Lumen OS")
    ap.add_argument("--out", help="куда сохранить .LOEF")
    ap.add_argument("--info", help="показать сведения о существующем .LOEF")
    args = ap.parse_args()
    if args.info:
        info = read_loef(args.info)
        print(f"LOEF v{info['version']}, флаги {info['flags']}, файл {info['file_size']} Б, нагрузка {info['payload_len']} Б, sha256 {info['sha256']}")
        print(info["manifest"], end="")
        return
    if not args.elf or not args.out:
        ap.error("нужны --elf и --out (или --info)")
    elf = open(args.elf, "rb").read()
    manifest = build_manifest(args.name, args.version, args.description, args.author)
    out = pack(elf, manifest)
    with open(args.out, "wb") as f:
        f.write(out)
    print(f"LOEF: {args.out} — {len(out)} Б (ELF {len(elf)} Б), sha256 {hashlib.sha256(elf).hexdigest()[:16]}…")


if __name__ == "__main__":
    main()
