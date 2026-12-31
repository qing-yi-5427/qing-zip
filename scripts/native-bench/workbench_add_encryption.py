"""Check mixed-strength ZIP updates on disposable, private desktop fixtures.

This test generates one known value for two writes, then independently checks
the local and central ZIP records and byte identity for retained members.
"""
from functools import partial
import hashlib
import os
import secrets
import struct
import zipfile

from workbench import Access, main, require, same_tree
from workbench_add import begin, source
from workbench_updates import ACCESS_NS, BASE_NS, DAY, MODES, STAMP
from workbench_vault import checked, launch, protected, type_known

KEEP = b"ordinary untouched text"
BEFORE = b"original public marker 7e048433"
AFTER = b"the selected replacement has a different length"
OLDER = b"preserved encrypted member from the first pass"
NEW = b"another new member"
INITIAL = {"keep.txt": KEEP, "replace.txt": BEFORE}
ADDITIONS = {"existing.txt": OLDER, "replace.txt": AFTER, "new.txt": NEW}


def digest(data):
    return hashlib.sha256(data).hexdigest()


def protection(extra):
    fields = {}
    while extra:
        require(len(extra) >= 4, "Truncated ZIP extra field")
        kind, size = struct.unpack_from("<HH", extra)
        require(size + 4 <= len(extra) and kind not in fields, "Invalid ZIP extra field")
        fields[kind] = extra[4:4 + size]
        extra = extra[4 + size:]
    if 0x9901 not in fields:
        return None
    version, vendor, strength, method = struct.unpack("<H2sBH", fields[0x9901])
    require(version in (1, 2) and vendor == b"AE" and strength in (1, 2, 3),
            "Invalid ZIP protection metadata")
    return ("AES" + str((128, 192, 256)[strength - 1]), method, version)


def inspect(path, plain, protected):
    raw = path.read_bytes()
    report = {"sha256": digest(raw), "members": {}}
    with zipfile.ZipFile(path) as archive:
        require(sorted(archive.namelist()) == sorted([*plain, *protected]),
                "Duplicate or unexpected member")
        for member in archive.infolist():
            name = member.filename
            start = member.header_offset
            require(raw[start:start+4] == b"PK\x03\x04", "Unexpected local header")
            flags, method = struct.unpack_from("<HH", raw, start + 6)
            nl, el = struct.unpack_from("<HH", raw, start + 26)
            body = start + 30 + nl + el
            require(raw[start+30:start+30+nl] == name.encode("ascii") and
                    body + member.compress_size <= len(raw), "Mismatched local entry")
            require((flags & 1) == (member.flag_bits & 1) and method == member.compress_type,
                    "Inconsistent local protection flags")
            central = protection(member.extra)
            require(central == protection(raw[body-el:body]), "Mismatched protection records")
            if name in plain:
                require(not flags & 1 and central is None, "Unexpected encryption of plain member")
                require(archive.read(member) == plain[name], "Retained plain content changed")
                label = "plain"
            else:
                label, member_size = protected[name]
                require((flags & 1) and method == 99 and central and central[0] == label and
                        member.file_size == member_size, "Selected encryption or member size differs")
            report["members"][name] = dict(mode=label, size=member.file_size,
                stored_sha256=digest(raw[body:body + member.compress_size]))
    report["old_marker_present"] = BEFORE in raw
    return report


def choose(w, method):
    w.button("加密方式 自动沿用原包或使用 AES256")
    w.button(method, Access.MENU)
    w.wait_for("加密方式 " + method)


def check(exe, root, out, result, mode="add"):
    conditional = mode != "add"
    additions = dict(ADDITIONS)
    if conditional:
        additions["keep.txt"] = b"older source, ignore this payload"
    supplied = secrets.token_hex(14)
    data = root / "ordinary"
    data.mkdir()
    target = data / "mixed.zip"
    with zipfile.ZipFile(target, "x", zipfile.ZIP_STORED) as archive:
        for name, body in INITIAL.items():
            archive.writestr(zipfile.ZipInfo(name, STAMP), body)
    for name, body in additions.items():
        with (data / name).open("xb") as stream:
            stream.write(body)
        if conditional:
            delta = -DAY if name == "keep.txt" else DAY
            os.utime(data/name, ns=(ACCESS_NS, BASE_NS + delta))
    original = result["initial"] = inspect(target, INITIAL, {})
    require(original["old_marker_present"], "Missing marker in original Store fixture")
    inherited = {"existing.txt": ("AES128", len(OLDER))}
    with launch(exe, [target], root/"first", out, result) as w:
        begin(w)
        source(w, data/"existing.txt")
        w.button("为新写入的文件设置密码")
        choose(w, "AES128")
        w.shot("01-new-setting")
        type_known(w, "密码", supplied)
        type_known(w, "确认密码", supplied)
        w.button("添加", Access.BUTTON)
        w.absent("输入路径")
        w.wait_for("添加文件  ·  mixed.zip  ·  已完成", Access.BUTTON)
        w.wait_for("existing.txt", Access.ENTRY)
        w.shot("02-mixed")
    mixed = result["mixed"] = inspect(target, INITIAL, inherited)
    require(mixed["old_marker_present"], "Unchanged initial member disappeared")
    with launch(exe, [target], root/"second", out, result) as w:
        begin(w)
        source(w, data/"replace.txt")
        source(w, data/"new.txt")
        w.wait_for("包内已有同名项目。replace.txt")
        if conditional:
            source(w, data/"keep.txt")
            w.button("更新方式 " + MODES["add"])
            w.button("同步所选范围" if mode == "sync" else MODES[mode], Access.MENU)
        w.wait_for("写入密码 输入原包密码")
        choose(w, "AES256")
        w.shot("03-reviewed")
        require(digest(target.read_bytes()) == mixed["sha256"], "Premature ZIP modification")
        type_known(w, "密码", supplied)
        if mode == "sync":
            w.button("核对同步清单", Access.BUTTON)
            w.wait_for("将删除包内 0 项。提交时会再次核对来源与原包。")
            require(digest(target.read_bytes()) == mixed["sha256"], "Sync preview wrote the ZIP")
            w.button("确认同步", Access.BUTTON)
        else:
            w.button("更新" if conditional else "添加并替换", Access.BUTTON)
        w.absent("输入路径")
        w.wait_for("添加文件  ·  mixed.zip  ·  已完成", Access.BUTTON)
        w.wait_for("existing.txt" if mode == "fresh" else "new.txt", Access.ENTRY)
        if mode == "fresh":
            w.absent("new.txt")
        w.shot("04-result")
    changed = {"replace.txt": AFTER}
    if mode != "fresh":
        changed["new.txt"] = NEW
    protected_members = {name: ("AES256", len(body)) for name, body in changed.items()}
    final = result["final"] = inspect(target, {"keep.txt": KEEP}, inherited | protected_members)
    for name in ("keep.txt", "existing.txt"):
        require(final["members"][name] == mixed["members"][name],
                "Retained member metadata or stored bytes changed")
    require(not final["old_marker_present"], "Original plain marker remains in the new ZIP")
    require(all((data / name).read_bytes() == value for name, value in additions.items()),
            "Input file changed")
    require(set(p.name for p in data.iterdir()) == {target.name, *additions},
            "Unexpected temporary files")
    decoded = root / "decoded"
    decoded.mkdir()
    copy = decoded / target.name
    copy.write_bytes(target.read_bytes())
    with launch(exe, ["--extract-here", copy], root/"read", out, result) as w:
        w.wait_for("需要密码")
        type_known(w, "密码", supplied)
        w.button("继续", Access.BUTTON)
        w.wait_for("查看结果")
    same_tree(decoded, {copy.name: target.read_bytes(), "keep.txt": KEEP, "existing.txt": OLDER, **changed})
    for profile in ("first", "second", "read"):
        checked(root/profile, supplied, False)
    require(digest(target.read_bytes()) == final["sha256"], "Verification changed original")
    result.update(mode=mode, older_input_skipped=conditional, replacement_mode_checked=True, renamed_or_skipped=False,
                  unselected_members_preserved=True, extracted_all_verified=True)


if __name__ == "__main__":
    cases = {"replace_plain": protected(check)}
    cases.update({m: protected(partial(check, mode=m)) for m in ("update", "fresh", "sync")})
    raise SystemExit(main(cases))
