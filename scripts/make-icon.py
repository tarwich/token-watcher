#!/usr/bin/env python3
"""Generate the app icon PNGs using only the Python stdlib.

Writes the same image at multiple sizes that Tauri's bundler expects.
The icon is a rounded teal square with a white "C" — a placeholder we
can swap later. We render at the largest size and downscale by simple
nearest-neighbour (good enough for a placeholder).
"""

import os
import struct
import zlib
from pathlib import Path

W = 1024
BG = (32, 178, 170, 255)       # light sea green
FG = (255, 255, 255, 255)
TRANSPARENT = (0, 0, 0, 0)

def render(size: int) -> bytes:
    pixels = [[TRANSPARENT] * size for _ in range(size)]
    radius = size // 2
    cx = cy = size / 2
    corner = size * 0.18
    # Rounded square fill
    for y in range(size):
        for x in range(size):
            # rounded corners using distance from nearest corner center
            ix = min(x, size - 1 - x)
            iy = min(y, size - 1 - y)
            if ix < corner and iy < corner:
                dx = corner - ix
                dy = corner - iy
                if dx * dx + dy * dy > corner * corner:
                    continue
            pixels[y][x] = BG
    # Draw a "C": a thick arc opening to the right
    r_outer = size * 0.34
    r_inner = size * 0.22
    for y in range(size):
        for x in range(size):
            dx = x - cx
            dy = y - cy
            d2 = dx * dx + dy * dy
            if r_inner * r_inner <= d2 <= r_outer * r_outer:
                # opening: skip points where x > cx and |dy| < r_inner * 0.7
                if dx > 0 and abs(dy) < r_inner * 0.85:
                    continue
                pixels[y][x] = FG
    # Encode as PNG
    raw = bytearray()
    for row in pixels:
        raw.append(0)  # filter type none
        for r, g, b, a in row:
            raw.extend((r, g, b, a))
    def chunk(tag: bytes, data: bytes) -> bytes:
        return (
            struct.pack(">I", len(data))
            + tag
            + data
            + struct.pack(">I", zlib.crc32(tag + data) & 0xffffffff)
        )
    sig = b"\x89PNG\r\n\x1a\n"
    ihdr = struct.pack(">IIBBBBB", size, size, 8, 6, 0, 0, 0)
    idat = zlib.compress(bytes(raw), 9)
    return sig + chunk(b"IHDR", ihdr) + chunk(b"IDAT", idat) + chunk(b"IEND", b"")


def main():
    here = Path(__file__).resolve().parent.parent
    out = here / "src-tauri" / "icons"
    out.mkdir(parents=True, exist_ok=True)
    # Render large once, then "downscale" by re-rendering at each size
    # (rendering is fast enough for placeholder icons).
    sizes = {
        "icon.png": 1024,
        "32x32.png": 32,
        "128x128.png": 128,
        "128x128@2x.png": 256,
        "tray.png": 44,
        "tray@2x.png": 88,
    }
    for name, size in sizes.items():
        (out / name).write_bytes(render(size))
        print(f"wrote {out / name} ({size}x{size})")


if __name__ == "__main__":
    main()
