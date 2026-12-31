"""Read the actual PE icon group without loading Setup, Uninstall or the GUI."""
from __future__ import annotations

import hashlib
import struct

RT_ICON, RT_GROUP_ICON = 3, 14
DIRECTORY = 1 << 31


def require(ok, reason):
    if not ok:
        raise ValueError("Native icon resources: " + reason)


def resource_table(data):
    """Locate the file-backed resource directory of a PE32 or PE32+ image."""
    require(data[:2] == b"MZ", "missing DOS header")
    pe, = struct.unpack_from("<I", data, 60)
    require(data[pe:pe+4] == b"PE\0\0", "missing PE signature")
    sections, = struct.unpack_from("<H", data, pe + 6)
    size, = struct.unpack_from("<H", data, pe + 20)
    optional = pe + 24
    magic, = struct.unpack_from("<H", data, optional)
    require(magic in (0x10B, 0x20B), "unexpected PE format")
    directories = optional + (112 if magic == 0x20B else 96)
    count, = struct.unpack_from("<I", data, directories - 4)
    table = optional + size
    require(count > 2 and directories + 24 <= table, "no resource directory")
    address, length = struct.unpack_from("<II", data, directories + 16)
    for row in range(table, table + 40 * sections, 40):
        rva, raw_size, offset = struct.unpack_from("<III", data, row + 12)
        if rva <= address and address + length <= rva + raw_size:
            start = offset + address - rva
            require(length >= 16 and start + length <= len(data), "short resource section")
            return memoryview(data)[start:start+length], address
    raise ValueError("Native icon resources: missing resource section")


def icons_from_group(group, icons):
    """Resolve RT_GROUP_ICON references. NSIS and the GUI use different image IDs."""
    require(len(group) >= 6, "truncated group")
    reserved, kind, count = struct.unpack_from("<HHH", group)
    require((reserved, kind) == (0, 1) and count and len(group) == 6 + 14 * count,
            "unexpected group layout")
    images, used = {}, set()
    for row in range(6, len(group), 14):
        w, h, colors, flags, planes, depth, size, ident = struct.unpack_from("<BBBBHHIH", group, row)
        require(w == h and (colors, flags, planes, depth) == (0, 0, 1, 32), "unexpected format")
        require(ident in icons and ident not in used, "invalid image reference")
        png = icons[ident]
        width = w or 256
        require(width not in images and size == len(png) and size >= 24
                and png.startswith(b"\x89PNG\r\n\x1a\n")
                and struct.unpack_from(">II", png, 16) == (width, width), "wrong PNG or size")
        images[width] = png
        used.add(ident)
    require(used == icons.keys(), "unreferenced icons")
    return images


def image_icons(path):
    """Require one unambiguous group and one matching language for every entry."""
    try:
        table, base = resource_table(path.read_bytes())

        def entries(offset, *, directory=True, root=False):
            named, numeric = struct.unpack_from("<HH", table, offset + 12)
            require(root or not named, "expected numeric icon ids")
            result = {}
            start = offset + 16 + 8 * named
            for row in range(start, start + 8 * numeric, 8):
                ident, child = struct.unpack_from("<II", table, row)
                require(ident < DIRECTORY and ident not in result
                        and bool(child & DIRECTORY) == directory, "invalid directory entry")
                result[ident] = child & ~DIRECTORY
            return result

        roots = entries(0, root=True)
        require(RT_ICON in roots and RT_GROUP_ICON in roots, "missing icon group")
        groups = entries(roots[RT_GROUP_ICON])
        require(len(groups) == 1, "multiple or missing groups")

        def payload(offset, language=None):
            languages = entries(offset, directory=False)
            require(len(languages) == 1 and (language is None or language in languages),
                    "ambiguous icon language")
            lang, item = next(iter(languages.items()))
            address, size = struct.unpack_from("<II", table, item)
            start = address - base
            require(0 <= start < start + size <= len(table), "truncated resource")
            return lang, bytes(table[start:start+size])

        lang, group = payload(next(iter(groups.values())))
        icons = {ident: payload(offset, lang)[1] for ident, offset in entries(roots[RT_ICON]).items()}
        return icons_from_group(group, icons)
    except struct.error as exc:
        raise ValueError("Native icon resources: truncated PE data") from exc


def verify_icons(images, *paths):
    for path in paths:
        require(image_icons(path) == images, f"wrong icon group for {path.name}")
    return {str(n): hashlib.sha256(data).hexdigest() for n, data in sorted(images.items())}
