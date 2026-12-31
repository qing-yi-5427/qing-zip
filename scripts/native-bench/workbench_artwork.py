"""Check the actual rendered marks per member, in both views and themes."""
from collections import Counter
from functools import lru_cache, partial

from PIL import Image

from browser import view
from creation_controls import seed
from workbench import Access, TEXT, archive, launch, main, require


MEMBERS = {
    "01 交付资料.zip": "zip", "02 源代码.7z": "7z", "03 摄影原片.rar": "rar",
    "04 服务备份.tar.gz": "tar", "05 日志.gz": "archive", "06 素材.7z.002": "7z",
    "07 补丁.zip.exe": "program", "08 清单.md": None,
}

# This independent palette catches accidental reuse of a single build-time
# image or a stale GPUI cache slot. Use the dominant coloured ink, allowing
# non-integral DPI, filtered edges, and compositing onto either paper tone.
def ramp(start, end):
    pairs = list(zip(bytes.fromhex(start), bytes.fromhex(end)))
    return [tuple(round(a + (b-a)*i/5) for a, b in pairs) for i in range(6)]


INK = {
    "zip": ramp("238afa", "1947c9"), "7z": ramp("4d758d", "183b52"),
    "rar": ramp("a15dea", "6025b2"), "tar": ramp("f59329", "ba3509"),
    "archive": ramp("0aacb2", "006779"),
    "program": [bytes.fromhex("3b62a4"), bytes.fromhex("9abff8")],
}


@lru_cache(maxsize=16384)
def belt(pixel):
    r, g, b = pixel
    if max(pixel) - min(pixel) < 48:
        return None
    for family, colours in INK.items():
        if any(max(abs(r-x), abs(g-y), abs(b-z)) <= 11 for x, y, z in colours):
            return family
    return None


def scores(image, rect, offset, scale, grid):
    left, top, right, bottom = rect
    if grid:
        inset = (right-left)//6
        lo, hi = left + inset, right - inset
    else:
        # Stay inside the name column after the checkbox, before the text.
        lo, hi = left + round(37*scale), left + round(70*scale)
    lo += offset
    hi += offset
    require(0 <= lo < hi <= image.width and 0 <= top < bottom <= image.height,
            f"Offscreen entry {rect}")
    pixels = image.load()
    counts = Counter(belt(pixels[x, y]) for y in range(top, bottom) for x in range(lo, hi))
    counts.pop(None, None)
    return dict(counts.most_common())


def measure(w, stem, grid):
    entries = {name: w.wait_for(name, Access.ENTRY).rect for name in MEMBERS}
    shot = w.shot(stem, .32)
    shot["entryRects"] = entries
    width = shot["client"][2]
    with Image.open(w.out/shot["image"]) as source:
        image = source.convert("RGB")
        dx = (source.width - width)//2
        return {name: scores(image, rect, dx, w.input.scale, grid)
                for name, rect in entries.items()}


def inspect(exe, root, out, result, *, theme):
    profile = root/"profile"
    seed(profile, theme=theme, iconSize=146)
    sample = root/"分发文件 · 十二月.zip"
    # Only suffix classification is under test. None of these members are
    # extracted, launched, previewed or passed to Windows for file icons.
    payload = archive({name: archive({"说明.txt": TEXT}) if name.endswith(".zip") else TEXT[:i*32]
                       for i, name in enumerate(MEMBERS, 1)})
    sample.write_bytes(payload)
    result.update(theme=theme, ink={})
    with launch(exe, [sample], profile, out, result) as w:
        for stem, label in (("01-detail", None), ("02-grid", "大图标"), ("03-restored", "详细信息")):
            if label:
                view(w, label)
            result["ink"][stem] = measure(w, stem, label == "大图标")
    require(sample.read_bytes() == payload, "Browsing changed the archive")
    for stem, frame in result["ink"].items():
        minimum = 80 if stem == "02-grid" else 10
        for name, family in MEMBERS.items():
            inks = frame[name]
            detail = f"{theme} {stem} {name} expected {family}, got {inks}"
            if family == "program":
                require(inks.get("zip", 0) < minimum and inks.get("program", 0) >= minimum//2, detail)
            elif family:
                require(next(iter(inks), None) == family and inks[family] >= minimum, detail)
                if stem == "02-grid":
                    require(inks[family] > 4*result["ink"]["01-detail"][name][family],
                            f"Large mark did not expand: {name}")


if __name__ == "__main__":
    raise SystemExit(main({theme: partial(inspect, theme=theme) for theme in ("light", "dark")}))
