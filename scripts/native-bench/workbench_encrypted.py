"""Known-input compatibility of encrypted archives, via the native UI only.

Each case creates its own disposable input and one matching secret. No
credential leaves a password field via command line, preferences or captures.
SFX files are opened as data by qing-zip, never executed.
"""
from functools import partial
import json
import secrets
import struct
import time
import zipfile

import win32con as wc

from creation_controls import choose, choices, current
from host import digest, require
from workbench import Access, TEXT, main
from workbench_vault import checked, launch, protected, type_known


AES = ["AES256", "AES192", "AES128"]
NAME = "成员清单.txt"
PAYLOAD = TEXT * 65


def verify_zip(path, method, scheme):
    """Read standard ZIP metadata, then leave the actual decoding to the program."""
    with zipfile.ZipFile(path) as archive:
        require(archive.namelist() == [NAME], "Unexpected ZIP entries")
        item = archive.getinfo(NAME)
        require(item.flag_bits & 1 and item.file_size == len(PAYLOAD), "Unprotected or wrong size")
        fields = {}
        extra = item.extra
        while extra:
            kind, size = struct.unpack_from("<HH", extra)
            require(size + 4 <= len(extra) and kind not in fields, "Bad extra field")
            fields[kind] = extra[4:4 + size]
            extra = extra[4 + size:]
        if scheme == "ZipCrypto":
            require(item.compress_type == method and 0x9901 not in fields, "Unexpected ZIP method")
        else:
            require(item.compress_type == 99, "Missing ZIP AES field")
            ver, vendor, strength, inner = struct.unpack("<H2sBH", fields[0x9901])
            expected = {"AES128": 1, "AES192": 2, "AES256": 3}[scheme]
            require(ver in (1, 2) and vendor == b"AE" and strength == expected and
                    inner == method, "ZIP payload and UI settings disagree")


def form(w, fmt):
    w.wait_for("开始压缩", Access.BUTTON)
    w.input.resize(round(680*w.input.scale), round(825*w.input.scale))
    time.sleep(.15)
    if fmt != "zip":
        choose(w, "格式", fmt.upper())
    w.button("设置密码")
    w.wait_for("确认密码", Access.EDIT)
    available = choices(w, "加密方式")
    expected = {"zip": AES+["ZipCrypto"], "zipx": AES, "sfx": ["AES256"], "7z": ["AES256"]}
    require(available == expected[fmt], "Algorithm list has changed")


def create(exe, root, out, result, *, fmt, scheme, header=None):
    profile = root/"profile"
    source = root/NAME
    source.write_bytes(PAYLOAD)
    known = secrets.token_hex(13)
    with launch(exe, ["--compress-files", source], profile, out, result) as w:
        form(w, fmt)
        if scheme != "AES256":
            choose(w, "加密方式", scheme)
        require(current(w, "加密方式") == scheme, "Algorithm was not retained")
        if header is None:
            w.absent("加密文件名")
        elif not header:
            w.button("加密文件名")
        else:
            w.wait_for("加密文件名")
        w.shot("01-options")
        type_known(w, "密码", known)
        type_known(w, "确认密码", known)
        w.button("开始压缩", Access.BUTTON)
        w.wait_for("查看结果")
        w.shot("02-created")
    suffix = "exe" if fmt == "sfx" else fmt
    archive = root/f"{NAME}.{suffix}"
    require(source.read_bytes() == PAYLOAD and archive.is_file(), "Creation failed")
    if header is None:
        verify_zip(archive, 95 if fmt == "zipx" else 8, scheme)
    else:
        if fmt == "sfx":
            require(archive.read_bytes().startswith(b"MZ"), "Missing SFX prefix")
        with launch(exe, [archive], profile, out, result) as w:
            if header:
                w.wait_for("需要密码")
                w.absent(NAME)
            else:
                w.wait_for(NAME, Access.ENTRY)
                w.absent("需要密码")
            w.shot("03-list")
    checked(profile, known, False)
    target = root/"restored"
    target.mkdir()
    copy = target/archive.name
    copy.write_bytes(archive.read_bytes())
    signature = digest(archive)
    with launch(exe, ["--extract-here", copy], profile, out, result) as w:
        w.wait_for("需要密码")
        require(not (target/NAME).exists(), "Output appeared before supplying a credential")
        w.shot("04-prompt")
        type_known(w, "密码", known)
        w.button("继续", Access.BUTTON)
        w.wait_for("查看结果")
        w.shot("05-decoded")
    checked(profile, known, False)
    require({p.name for p in target.iterdir()} == {copy.name, NAME}, "Unexpected output")
    require(digest(archive) == digest(copy) == signature and
            (target/NAME).read_bytes() == source.read_bytes() == PAYLOAD, "Payload changed")
    require(known not in json.dumps(result), "Unexpected credential in run data")
    result.update(archive_sha256=signature, format=fmt, method=scheme,
                  header=header, restored_bytes=len(PAYLOAD))


def validate(exe, root, out, result):
    profile = root/"profile"
    source = root/NAME
    source.write_bytes(PAYLOAD)
    known = secrets.token_hex(13)
    with launch(exe, ["--compress-files", source], profile, out, result) as w:
        form(w, "zip")
        w.button("开始压缩")
        w.wait_for("请填写密码，或取消设置密码。")
        w.shot("01-empty")
        type_known(w, "确认密码", known)
        w.button("设置密码")
        w.wait_for("请先清空确认密码，再关闭加密。")
        w.button("确认密码", Access.EDIT)
        require(w.wait_for("确认密码", Access.EDIT).focus, "Missing confirmation focus")
        w.input.key(wc.VK_END)
        for _ in known:
            w.input.key(wc.VK_BACK)
        w.button("设置密码")
        w.absent("确认密码")
        w.button("设置密码")
        result["confirmation_only_blocked"] = True
        type_known(w, "密码", known)
        w.button("开始压缩")
        w.wait_for("两次输入的密码不一致。")
        w.button("设置密码")
        w.wait_for("请先清空已填密码，再关闭加密。")
        type_known(w, "确认密码", known)
        choose(w, "格式", "TAR")
        w.wait_for("当前格式不支持加密。请更换格式，或清空密码后取消设置。")
        w.button("开始压缩")
        w.wait_for("此格式不支持选定的加密方式。请更换格式或明确取消设置密码。")
        require({p for p in root.iterdir() if p.is_file()} == {source}, "Created a plain archive")
        choose(w, "格式", "ZIP")
        w.button("开始压缩")
        w.wait_for("查看结果")
        w.shot("02-corrected")
    checked(profile, known, False)
    verify_zip(root/f"{NAME}.zip", 8, "AES256")
    require(source.read_bytes() == PAYLOAD, "Source changed")
    result.update(empty=True, mismatch=True, retained=True, incompatible=True, corrected=True)


CASES = {f"{fmt}_{method.lower()}": protected(partial(create, fmt=fmt, scheme=method))
         for fmt in ("zip", "zipx") for method in (AES+["ZipCrypto"] if fmt == "zip" else AES)}
CASES.update({f"{fmt}_{option}": protected(partial(create, fmt=fmt, scheme="AES256", header=hide))
              for fmt in ("7z", "sfx") for option, hide in [("locked", True), ("visible", False)]})
CASES["validate"] = protected(validate)


if __name__ == "__main__":
    raise SystemExit(main(CASES))
