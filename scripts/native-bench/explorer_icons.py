"""Draw only our icon handles on an offscreen DIB. No Explorer changes."""
import argparse
import ctypes as c
from ctypes import wintypes as w
import hashlib
import json
from pathlib import Path
import struct

from PIL import Image
import win32con as wc
import win32gui as g

SIZES = (16, 20, 24, 28, 32, 36, 40, 48, 64, 96, 128, 256)
TYPES = ("zip", "7z", "rar", "tar", "archive")


def icon(dc, file, x, y, n):
    h = g.LoadImage(0, str(file), wc.IMAGE_ICON, n, n, wc.LR_LOADFROMFILE)
    try:
        g.DrawIconEx(dc, x, y, h, n, n, 0, 0, wc.DI_NORMAL)
    finally:
        g.DestroyIcon(h)


def fill(dc, x, y, right, bottom, dark):
    brush = g.CreateSolidBrush(0x282420 if dark else 0xFCFAF9)
    try:
        g.FillRect(dc, (x, y, right, bottom), brush)
    finally:
        g.DeleteObject(brush)


def board(directory, *, dark=None, compact=False):
    files = [directory / f"{name}.ico" for name in TYPES]
    width = sum(SIZES) + 13 * 12
    height = 266 * len(TYPES)
    if compact:
        width, height = 180 * len(TYPES), 420
    rows = []
    # A memory DC with a top-down DIB, no screen or desktop captured.
    dc = g.CreateCompatibleDC(0)
    make = c.windll.gdi32.CreateDIBSection
    make.restype = w.HBITMAP
    make.argtypes = (w.HDC, c.c_void_p, w.UINT, c.POINTER(c.c_void_p), w.HANDLE, w.DWORD)
    header = struct.pack("<IiiHHIIiiII", 40, width, -height, 1, 32, 0, 0, 0, 0, 0, 0)
    bits = c.c_void_p()
    bitmap = make(dc, header, 0, c.byref(bits), 0, 0)
    if not bitmap or not bits.value:
        g.DeleteDC(dc)
        raise c.WinError()
    prev = g.SelectObject(dc, bitmap)
    try:
        if compact:
            for i in range(2):
                top = 210*i
                fill(dc, 0, top, width, top+210, bool(i))
                for j, file in enumerate(files):
                    path = file.resolve(strict=True)
                    x = 180*j
                    icon(dc, path, x+26, top+16, 128)
                    for offset, n in [(29,16), (61,24), (105,48)]:
                        icon(dc, path, x+offset, top+172-n//2, n)
        else:
            for i, file in enumerate(files):
                top = 266*i
                night = bool(i % 2) if dark is None else dark
                fill(dc, 0, top, width, top+266, night)
                x = 12
                for n in SIZES:
                    y = top + (266-n)//2
                    icon(dc, file.resolve(strict=True), x, y, n)
                    rows.append((file.stem, x, y, n))
                    x += n + 12
        c.windll.gdi32.GdiFlush()
        result = Image.frombytes("RGB", (width, height), c.string_at(bits, width*height*4), "raw", "BGRX")
    finally:
        g.SelectObject(dc, prev)
        g.DeleteObject(bitmap)
        g.DeleteDC(dc)
    frames = {}
    for kind, x, y, n in rows:
        data = result.crop((x, y, x+n, y+n))
        if max(high - low for low, high in data.getextrema()) < 40:
            raise ValueError(f"Empty {kind} {n}")
        frames.setdefault(kind, {})[n] = hashlib.sha256(data.tobytes()).hexdigest()
    return result, frames


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("directory", type=Path)
    parser.add_argument("out", type=Path)
    args = parser.parse_args()
    image, frames = board(args.directory)
    args.out.mkdir(parents=True, exist_ok=False)
    image.save(args.out/"explorer.png")
    board(args.directory, compact=True)[0].save(args.out/"formats.png")
    record = dict(pixels=frames, icons={k:hashlib.sha256((args.directory/f"{k}.ico").read_bytes()).hexdigest()
                                        for k in TYPES})
    for tone in ("light", "dark"):
        preview, rendered = board(args.directory, dark=tone == "dark")
        for n in SIZES:
            if len({rendered[k][n] for k in TYPES}) != len(TYPES):
                raise ValueError(f"Identical {n}px icon in {tone}")
        preview.save(args.out / f"{tone}.png")
        record[tone] = rendered
    (args.out/"explorer.json").write_text(json.dumps(record, indent=2), encoding="utf8")
    print(len(frames), "formats,", len(SIZES), "sizes per format")


if __name__ == "__main__":
    main()
