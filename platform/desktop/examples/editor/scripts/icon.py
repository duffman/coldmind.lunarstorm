"""Draws the editor's app icon, assets/icon.png (1024x1024 RGBA), with no image library.

A page with lines of text and a folded corner on a deep-blue rounded square, and a crescent
moon for LunarStorm. Shapes are signed distance functions; a pixel's coverage is its
distance to the edge clamped to one pixel, which anti-aliases every edge.

Decision: 1024 px, the largest macOS icon size; `lunar-pack` scales it into the `.icns`.
The rounded square fills the 824 px body of Apple's 1024 px icon grid, so the icon
matches the size of the system's own icons in the Dock.

Run: `python3 -I scripts/icon.py` from the project directory.
"""
import math
import pathlib
import struct
import zlib

SIZE = 1024
OUT = pathlib.Path(__file__).resolve().parent.parent / "assets/icon.png"


def rounded_box(x, y, left, top, right, bottom, radius):
    """Signed distance from (x, y) to a rounded rectangle (negative inside)."""
    cx, cy = (left + right) / 2, (top + bottom) / 2
    hx, hy = (right - left) / 2 - radius, (bottom - top) / 2 - radius
    dx, dy = abs(x - cx) - hx, abs(y - cy) - hy
    outside = math.hypot(max(dx, 0), max(dy, 0))
    return outside + min(max(dx, dy), 0) - radius


def circle(x, y, cx, cy, r):
    """Signed distance from (x, y) to a circle."""
    return math.hypot(x - cx, y - cy) - r


def coverage(distance):
    """How much of the pixel a shape covers, from its signed distance."""
    return min(max(0.5 - distance, 0.0), 1.0)


def over(base, color, alpha):
    """`color` with `alpha` composited over the RGBA pixel `base`."""
    if alpha <= 0:
        return base
    r, g, b, a = base
    out_a = alpha + a * (1 - alpha)
    mix = lambda c, d: (c * alpha + d * a * (1 - alpha)) / out_a if out_a else 0
    return (mix(color[0], r), mix(color[1], g), mix(color[2], b), out_a)


# The page: corners, the folded top-right corner, and the text lines on it.
PAGE = (300, 230, 700, 800)
FOLD = 96
LINES = [(370, 380, 630), (370, 450, 610), (370, 520, 630), (370, 590, 560), (370, 660, 500)]


def pixel(x, y):
    """The RGBA colour (0..1) at the centre of pixel (x, y)."""
    color = (0.0, 0.0, 0.0, 0.0)
    # Background: rounded square, vertical gradient from deep blue to violet.
    t = (y - 100) / 824
    background = (0.11 + 0.12 * t, 0.15 + 0.03 * t, 0.36 + 0.12 * t)
    color = over(color, background, coverage(rounded_box(x, y, 100, 100, 924, 924, 185)))
    # Crescent moon, top right: a disc minus an offset disc.
    moon = max(circle(x, y, 790, 250, 78), -circle(x, y, 822, 222, 66))
    color = over(color, (0.98, 0.91, 0.66), coverage(moon))
    # The page with its top-right corner cut off along the fold.
    left, top, right, bottom = PAGE
    body = rounded_box(x, y, left, top, right, bottom, 28)
    cut = ((x - (right - FOLD)) - (y - top)) / math.sqrt(2)  # > 0 beyond the fold line
    color = over(color, (0.98, 0.98, 0.99), coverage(max(body, cut)))
    # The folded-over corner: the triangle under the fold line.
    fold = max(-(x - (right - FOLD)), y - (top + FOLD), cut)
    color = over(color, (0.80, 0.82, 0.90), coverage(fold))
    # Text lines, and an accent caret after the last one.
    for x0, y0, x1 in LINES:
        color = over(color, (0.62, 0.66, 0.80), coverage(rounded_box(x, y, x0, y0 - 13, x1, y0 + 13, 13)))
    caret_x = LINES[-1][2] + 34
    color = over(color, (0.40, 0.55, 1.0), coverage(rounded_box(x, y, caret_x, 630, caret_x + 16, 690, 8)))
    return color


def png(rows):
    """PNG bytes for RGBA rows of 0..255 values."""
    def chunk(kind, data):
        return struct.pack(">I", len(data)) + kind + data + struct.pack(">I", zlib.crc32(kind + data) & 0xFFFFFFFF)

    raw = b"".join(b"\x00" + bytes(row) for row in rows)
    header = struct.pack(">IIBBBBB", SIZE, SIZE, 8, 6, 0, 0, 0)
    return b"\x89PNG\r\n\x1a\n" + chunk(b"IHDR", header) + chunk(b"IDAT", zlib.compress(raw, 9)) + chunk(b"IEND", b"")


def main():
    rows = []
    for y in range(SIZE):
        row = []
        for x in range(SIZE):
            r, g, b, a = pixel(x + 0.5, y + 0.5)
            row += [round(r * 255), round(g * 255), round(b * 255), round(a * 255)]
        rows.append(row)
    OUT.parent.mkdir(parents=True, exist_ok=True)
    OUT.write_bytes(png(rows))
    print(f"{OUT}: {OUT.stat().st_size} bytes")


main()
