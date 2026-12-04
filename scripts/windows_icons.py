#!/usr/bin/env python3
"""Derive the Windows icons from assets/icon.png.

The app icon is drawn for macOS: a squircle, inset on a transparent canvas. A square crop of it has sharp corners and the
lock sits against the edge, so Windows gets a mark of its own: a dark rounded square (16% corner radius) with the lock
centered in it, 15% clear of each edge.

- assets/windows/mark.png: the mark at 256 px, for the Windows title bar (`shell::windows_mark`).
- assets/windows/icon.ico: the executable's icon, which build.rs links in as a resource for Explorer, the taskbar and
  shortcuts. As NSH makes them: 32-bit bitmaps at 16, 20, 24, 32, 40, 48 and 64 px, and the 256 px PNG.

Run it again after assets/icon.png changes.
"""

import io
import struct
from pathlib import Path

from PIL import Image

ROOT = Path(__file__).resolve().parent.parent
SOURCE = ROOT / "assets/icon.png"
OUT = ROOT / "assets/windows"
SIDE = 1024
PLATE = (34, 34, 34)
BITMAP_SIZES = [16, 20, 24, 32, 40, 48, 64]


def is_plate(pixel: tuple[int, int, int, int]) -> bool:
    """The artwork's plate gray, its darker edge included. The lock's metal is the same hue but brighter."""
    r, g, b, a = pixel
    if a < 16:
        return True
    return max(r, g, b) - min(r, g, b) <= 18 and (r * 3 + g * 6 + b) // 10 < 60


def cover(x: int, y: int, radius: float) -> float:
    """Coverage of the rounded square at pixel (x, y): 0 outside, 1 inside, a one-pixel edge between."""
    half = SIDE / 2
    qx = abs(x + 0.5 - half) - (half - radius)
    qy = abs(y + 0.5 - half) - (half - radius)
    outside = (max(qx, 0.0) ** 2 + max(qy, 0.0) ** 2) ** 0.5
    sdf = outside + min(max(qx, qy), 0.0) - radius
    return min(max(0.5 - sdf, 0.0), 1.0)


def scaled(image: Image.Image, width: int, height: int) -> Image.Image:
    """`image` resized through premultiplied alpha, so clear edges do not pick up a dark fringe."""
    if image.size == (width, height):
        return image.copy()
    return image.convert("RGBa").resize((width, height), Image.Resampling.LANCZOS).convert("RGBA")


def mark() -> Image.Image:
    source = Image.open(SOURCE).convert("RGBA")
    width, height = source.size
    pixels = source.load()
    art = [(x, y) for y in range(height) for x in range(width) if not is_plate(pixels[x, y])]
    canvas = Image.new("RGBA", (SIDE, SIDE), (0, 0, 0, 0))
    plate = canvas.load()
    radius = SIDE * 0.16
    for y in range(SIDE):
        for x in range(SIDE):
            c = cover(x, y, radius)
            if c > 0:
                plate[x, y] = (*PLATE, round(c * 255))
    if not art:
        return canvas
    left, top = min(x for x, _ in art), min(y for _, y in art)
    right, bottom = max(x for x, _ in art), max(y for _, y in art)
    glyph = Image.new("RGBA", (right - left + 1, bottom - top + 1), (0, 0, 0, 0))
    glyph_pixels = glyph.load()
    for x, y in art:
        glyph_pixels[x - left, y - top] = pixels[x, y]
    pad = SIDE * 0.15
    inner = max(round(SIDE - 2 * pad), 1)
    drawn_width = max(round(glyph.width * inner / glyph.height), 1)
    placed = scaled(glyph, drawn_width, inner)
    canvas.alpha_composite(placed, ((SIDE - drawn_width) // 2, round(pad)))
    return canvas


def bitmap(image: Image.Image) -> bytes:
    """An icon directory's bitmap: a BITMAPINFOHEADER of twice the height (image and mask), BGRA rows bottom up, then
    an all-zero 1-bit mask."""
    size = image.width
    out = bytearray(struct.pack("<IiiHH", 40, size, size * 2, 1, 32) + bytes(24))
    pixels = image.load()
    for y in reversed(range(size)):
        for x in range(size):
            r, g, b, a = pixels[x, y]
            out += bytes((b, g, r, a))
    out += bytes((size + 31) // 32 * 4 * size)
    return bytes(out)


def ico(images: list[tuple[int, bytes]]) -> bytes:
    """An .ico file: ICONDIR, one ICONDIRENTRY per image, then the images."""
    head = struct.pack("<HHH", 0, 1, len(images))
    offset = len(head) + 16 * len(images)
    entries, data = b"", b""
    for size, payload in images:
        side = 0 if size >= 256 else size
        entries += struct.pack("<BBBBHHII", side, side, 0, 0, 1, 32, len(payload), offset + len(data))
        data += payload
    return head + entries + data


def main() -> None:
    OUT.mkdir(parents=True, exist_ok=True)
    plate = mark()
    png = io.BytesIO()
    scaled(plate, 256, 256).save(png, "PNG", optimize=True)
    (OUT / "mark.png").write_bytes(png.getvalue())
    images = [(size, bitmap(scaled(plate, size, size))) for size in BITMAP_SIZES]
    images.append((256, png.getvalue()))
    (OUT / "icon.ico").write_bytes(ico(images))
    print(f"wrote {OUT.relative_to(ROOT)}/mark.png and icon.ico")


if __name__ == "__main__":
    main()
