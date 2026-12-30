#!/usr/bin/env python3
"""Rasterise DejaVu glyph atlases for Lumen OS.

Output format (little endian):
  header : "LFNT" u16 size u16 ascent u16 descent u16 line_height u16 count u16 pad  (16 bytes)
  record : u32 cp, u16 w, u16 h, i16 xoff, i16 yoff, u16 adv, u16 pad, u32 off   (20 bytes)
  data   : w*h coverage bytes (alpha)
"""
import os
import struct
import sys

from PIL import Image, ImageDraw, ImageFont

ROOT = os.path.dirname(os.path.dirname(os.path.abspath(__file__)))
FONT_DIR = os.path.join(ROOT, "assets", "fonts")
OUT_DIR = os.path.join(ROOT, "assets")

BASE_CHARS = [chr(c) for c in range(0x20, 0x7F)]
CYR = [chr(c) for c in range(0x400, 0x460)]
EXTRA = "«»–—…№•·×✓←→↑↓◀▶‹›°±©®"
ALL = "".join(dict.fromkeys(BASE_CHARS + CYR + list(EXTRA)))
ALL = "".join(sorted(set(ALL), key=ord))

FACES = [
    ("DejaVuSans.ttf", "", [13, 15, 17, 22, 30, 56]),
    ("DejaVuSans-Bold.ttf", "b", [13, 15, 17, 22, 30]),
]


def build(ttf, suffix, size):
    path = os.path.join(FONT_DIR, ttf)
    font = ImageFont.truetype(path, size)
    ascent, descent = font.getmetrics()
    line_height = ascent + descent
    glyphs = []
    for ch in ALL:
        try:
            bbox = font.getbbox(ch, anchor="ls")
        except Exception:
            continue
        x0, y0, x1, y1 = bbox
        w, h = x1 - x0, y1 - y0
        adv = int(round(font.getlength(ch)))
        data = b""
        if w > 0 and h > 0:
            img = Image.new("L", (w, h), 0)
            ImageDraw.Draw(img).text((-x0, -y0), ch, font=font, fill=255, anchor="ls")
            data = img.tobytes()
            if not any(data):
                data = b""
        xoff = max(-32768, min(32767, x0))
        yoff = max(-32768, min(32767, ascent + y0))
        glyphs.append((ord(ch), w, h, xoff, yoff, adv, data))
    out = bytearray()
    out += struct.pack("<4sHHHHHH", b"LFNT", size, ascent, descent, line_height, len(glyphs), 0)
    offset = 0
    for cp, w, h, xoff, yoff, adv, data in glyphs:
        out += struct.pack("<IHHhhHHI", cp, w, h, xoff, yoff, adv, 0, offset)
        offset += len(data)
    for _, _, _, _, _, _, data in glyphs:
        out += data
    name = f"font_{size}{suffix}.bin"
    with open(os.path.join(OUT_DIR, name), "wb") as f:
        f.write(out)
    print(f"{name}: {len(out)} bytes, {len(glyphs)} glyphs, ascent={ascent} descent={descent} lh={line_height}")


def main():
    for ttf, suffix, sizes in FACES:
        for size in sizes:
            build(ttf, suffix, size)


if __name__ == "__main__":
    main()
