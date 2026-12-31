"""Rebuild the small CJK ZIP filename model from Unicode 17.0.0, offline.

Download https://www.unicode.org/Public/17.0.0/ucd/Unihan.zip and
https://raw.githubusercontent.com/unicode-org/cldr/release-48/common/main/ko.xml separately.
See licenses/unicode/UNICODE-LICENSE.txt. No end-user filenames are used.
"""
import argparse
import hashlib
import zipfile
import xml.etree.ElementTree as ET
from pathlib import Path

SHA256 = "f7a48b2b545acfaa77b2d607ae28747404ce02baefee16396c5d2d7a8ef34b5e"
ROOT = Path(__file__).resolve().parents[1]
OUT = ROOT / "qzip-rs/src/zip_names/han.bin"


def build(source):
    if hashlib.sha256(source.read_bytes()).hexdigest() != SHA256:
        raise ValueError("Unihan.zip does not match Unicode 17.0.0")
    flags = bytearray(0xA000 - 0x4E00)
    with zipfile.ZipFile(source) as archive:
        for name in ("IRGSources", "OtherMappings", "Readings"):
            for line in archive.read(f"Unihan_{name}.txt").decode("utf-8").splitlines():
                if not line.startswith("U+"):
                    continue
                key, field, value = line.split("\t")
                index = int(key[2:], 16) - 0x4E00
                if not 0 <= index < len(flags):
                    continue
                if field == "kIICore":
                    for bit, locale in enumerate("GTHJ"):
                        if locale in value[1:]:
                            flags[index] |= 1 << bit
                elif field == "kJoyoKanji":
                    flags[index] |= 16
                elif field == "kTGH" and int(value.split(":")[-1]) <= 3500:
                    flags[index] |= 32
                elif field == "kHanyuPinlu":
                    flags[index] |= 64
    return flags


def korean(source):
    if hashlib.sha256(source.read_bytes()).hexdigest() != "41d80dfb7ee5a6c8227940db5f672eb5712765a3aa28ffed7bbe641a82bbeeda":
        raise ValueError("ko.xml does not match CLDR release 48")
    # Locale labels contain words. Ignore enumerated character sets and
    # patterns, which also contain syllables rarely encountered in names.
    flags = bytearray((0xD7A4 - 0xAC00 + 7) // 8)
    for node in ET.parse(source).iter():
        if not node.text or node.tag.startswith(("exemplar", "pattern")) or node.text.startswith("["):
            continue
        for char in node.text:
            offset = ord(char) - 0xAC00
            if 0 <= offset < 0xD7A4 - 0xAC00:
                flags[offset // 8] |= 1 << (offset % 8)
    return flags


if __name__ == "__main__":
    parser = argparse.ArgumentParser()
    parser.add_argument("unihan", type=Path)
    parser.add_argument("ko", type=Path)
    parser.add_argument("--check", action="store_true")
    args = parser.parse_args()
    for target, data in ((OUT, build(args.unihan)), (OUT.with_name("hangul.bin"), korean(args.ko))):
        if args.check:
            if target.read_bytes() != data:
                raise SystemExit(f"Table mismatch: {target}")
        else:
            target.parent.mkdir(exist_ok=True)
            target.write_bytes(data)
        print(hashlib.sha256(data).hexdigest(), len(data))
