"""Decode generated raster fixtures and plaintext suffixes inside native preview.

AVIF depends on the host's existing WIC decoder. A missing decoder must yield
an explicit diagnostic and no pixels. No codec installation or viewer launch.
"""
from __future__ import annotations

from io import BytesIO
import base64
import subprocess
from PIL import Image

from browser import view
from host import digest
from preview import close, controls, frame, has, open_readonly, sample, tile_matches
from workbench import Access, launch, main, require, until


ENCODERS = {"png": "PNG", "jpg": "JPEG", "jpeg": "JPEG", "gif": "GIF", "webp": "WEBP",
            "bmp": "BMP", "tif": "TIFF", "tiff": "TIFF", "ico": "ICO", "avif": "AVIF"}
TEXT_EXT = ("txt md markdown log csv tsv json jsonl xml yaml yml toml ini cfg conf config "
            "properties html htm css js mjs cjs ts tsx jsx rs py java c h cpp hpp cs sql "
            "sh bat ps1 svg srt ass vtt tex vue go kt dart rb php").split()
NAMES = ("README LICENSE NOTICE CHANGELOG AUTHORS Makefile Dockerfile .gitignore "
         ".editorconfig .env").split()


def raster(kind, color):
    buffer = BytesIO()
    size = (128, 128) if kind == "ICO" else (150, 108)
    image = Image.new("RGBA" if kind == "ICO" else "RGB", size, color)
    kwargs = {"sizes": [size]} if kind == "ICO" else (
        {"quality": 98} if kind in {"JPEG", "AVIF", "WEBP"} else {})
    image.save(buffer, format=kind, **kwargs)
    buffer.seek(0)
    with Image.open(buffer) as decoded:
        require(decoded.format == kind and decoded.size == size, "Fixture encoder mismatch")
        expected = decoded.convert("RGB").getpixel((size[0]//2, size[1]//2))
    return buffer.getvalue(), size, expected


def wic_pixel(data):
    """Read the generated AVIF through Windows independently of the app.

    WIC and Pillow's AVIF decoder can apply different color matrices. Keep
    the same strict per-channel tolerance as for all other formats.
    """
    command = """
    $ErrorActionPreference = "Stop"
    Add-Type -AssemblyName PresentationCore
    $bytes = [Convert]::FromBase64String([Console]::In.ReadToEnd())
    $stream = [IO.MemoryStream]::new($bytes, $false)
    $decoder = [Windows.Media.Imaging.BitmapDecoder]::Create($stream,
        [Windows.Media.Imaging.BitmapCreateOptions]::IgnoreColorProfile,
        [Windows.Media.Imaging.BitmapCacheOption]::OnLoad)
    $view = [Windows.Media.Imaging.FormatConvertedBitmap]::new(
        $decoder.Frames[0], [Windows.Media.PixelFormats]::Bgra32, $null, 0)
    $sample = [byte[]]::new(4)
    $view.CopyPixels([Windows.Int32Rect]::new(45,45,1,1), $sample, 4, 0)
    [Console]::Write((($sample[2],$sample[1],$sample[0]) -join " "))
    """
    value = subprocess.check_output(
        ["pwsh", "-NoLogo", "-NonInteractive", "-NoProfile", "-Command", command],
        input=base64.b64encode(data), timeout=10, creationflags=subprocess.CREATE_NO_WINDOW)
    color = tuple(map(int, value.split()))
    require(len(color) == 3 and all(0 <= k <= 255 for k in color), "WIC sample missing")
    return color


def rasters(exe, root, out, result):
    files, cases = {}, {}
    for n, (ext, kind) in enumerate(ENCODERS.items()):
        color = (25 + 18*n, 180 - 14*n, 53 + (n*53) % 169)
        data, size, expected = raster(kind, color)
        name = f"{n:02d}-色块." + (ext.upper() if n % 2 else ext)
        files[name] = data
        cases[name] = (kind, size, expected)
    path = sample(root, "位图.zip", files)
    original = digest(path)
    included = []
    with launch(exe, [path], root/"profile", out, result) as w:
        for n, (name, (kind, size, color)) in enumerate(cases.items()):
            open_readonly(w, name)
            if kind == "AVIF":
                unavailable = "系统缺少可用的 AVIF 解码器或图像损坏"
                until(lambda: any(unavailable in t or " 像素" in t for t in controls(w)),
                      "AVIF produced neither a decoded image nor the expected diagnostic")
                if any(unavailable in t for t in controls(w)):
                    result["avif"] = "wic-unavailable"
                    w.shot(f"{n:02d}-wic-unavailable")
                    close(w, name)
                    continue
                reference = wic_pixel(files[name])
                result["avif"] = dict(status="decoded", pillow=color, wic=reference)
                color = reference
                cases[name] = (kind, size, color)
            frame(w, *size, color, f"{n:02d}-{kind.lower()}")
            included.append(name)
            close(w, name)
        view(w, "大图标")
        for name in included:
            until(lambda: tile_matches(w, name, cases[name][2]), f"Missing tile for {name}")
        w.shot("10-gallery")
    require(digest(path) == original, "Viewing altered a raster archive")
    result.update(archive=original, verified_pixels=included, tile_count=len(included))


def plaintext(exe, root, out, result):
    names = [f"read-{i:02d}.{ext.upper() if i % 2 else ext}"
             for i, ext in enumerate(TEXT_EXT)] + NAMES
    verified = {}
    for offset in range(0, len(names), 9):
        portion = names[offset:offset+9]
        data = {s: f"只读  ·  {s}".encode("utf-8") for s in portion}
        source = sample(root, f"文本-{offset}.zip", data)
        checksum = digest(source)
        with launch(exe, [source], root/"profile", out, result) as w:
            for i, name in enumerate(portion):
                w.wait_for(name, Access.ENTRY)
                open_readonly(w, name)
                has(w, data[name].decode("utf-8"))
                w.wait_for("复制文本", Access.BUTTON)
                if i in {0, len(portion)-1}:
                    w.shot(f"{offset+i:02d}-plaintext")
                close(w, name)
        require(digest(source) == checksum, "Viewing altered a text archive")
        verified[source.name] = checksum
    result.update(verified_names=names, originals=verified)


if __name__ == "__main__":
    raise SystemExit(main({case.__name__: case for case in (rasters, plaintext)}))
