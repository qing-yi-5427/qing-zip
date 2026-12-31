"""Save only the reviewed preview member. All sources are private fixtures.

No external viewer, OS clipboard, recycle action or existing archive is used.
"""
import secrets
import zipfile

import win32con as wc

from creation_controls import read_prefs, seed
from host import digest
from preview import GREEN, RED, frame, has, open_readonly, png, sample
from workbench import Access, TEXT, archive, main, require, same_tree, until
from workbench_add import source as add_source
from workbench_output import edit
from workbench_scope import plain
from workbench_vault import checked, launch, type_known


def setup(exe, root):
    require(b"QING_ZIP_ISOLATED" in exe.read_bytes(), "An isolated build is required")
    directory = root/"original"
    directory.mkdir()
    profile = root/"profile"
    seed(profile, openAfter=False, closeAfter=False, overwrite="error", reduceMotion=True)
    return directory, profile


def saved(profile, original, before, member, target, payload, result):
    # Check after shutdown so a temporary extraction cannot count as a saved file.
    expected = {original.name: before}
    if original.parent in target.parents:
        expected[member] = payload
    else:
        same_tree(target.parent, {member: payload})
    same_tree(original.parent, expected)
    require(read_prefs(profile)["recent"] == [str(original)],
            "An inner file or private working copy entered recent files")
    result.update(archive_sha256=digest(original), extracted_sha256=digest(target),
                  saved_member=member, recent_outer_only=True)


def save(w, member, target, payload, original, *, custom=False):
    w.button("解压此项", Access.BUTTON)
    w.wait_for("解压当前文件")
    w.wait_for("文件  " + member)
    plain(w)
    if custom:
        edit(w, "保存到", str(target.parent), str(original.parent))
    w.shot("03-confirm")
    w.button("解压", Access.BUTTON)
    until(lambda: target.read_bytes() == payload, "Preview extraction missing or incorrect", 25)
    w.absent("解压当前文件")
    w.shot("04-saved")


def in_nested(exe, root, out, result, *, custom):
    directory, profile = setup(exe, root)
    inner = archive({"old.txt": TEXT, "sibling.txt": b"inner sibling"})
    middle = archive({"inner.zip": inner, "old.txt": b"middle file"})
    original = sample(directory, "outer.zip", {"middle.zip": middle, "old.txt": b"outer file"})
    before = original.read_bytes()
    member = "old.txt"
    target = (root/"chosen" if custom else directory)/member
    with launch(exe, [original], profile, out, result) as w:
        for source, expected in [("middle.zip", "inner.zip"), ("inner.zip", "sibling.txt")]:
            w.button(source, Access.ENTRY)
            w.submit()
            w.wait_for(expected, Access.ENTRY)
        open_readonly(w, member)
        has(w, "青栀设计")
        w.shot("01-preview")
        save(w, member, target, TEXT, original, custom=custom)
        w.wait_for("sibling.txt", Access.ENTRY)
    saved(profile, original, before, member, target, TEXT, result)
    result.update(nested_levels=2, destination="chosen" if custom else "outer")


def nested(exe, root, out, result):
    in_nested(exe, root, out, result, custom=False)


def custom(exe, root, out, result):
    in_nested(exe, root, out, result, custom=True)


def image(exe, root, out, result):
    directory, profile = setup(exe, root)
    member = "B/相片.png"
    first = png(238, 130, RED)
    second = png(208, 155, GREEN)
    original = sample(directory, "album.zip", {"相片.png": first, member: second})
    before = original.read_bytes()
    target = directory/member
    with launch(exe, [original], profile, out, result) as w:
        open_readonly(w, "相片.png")
        frame(w, 238, 130, RED, "01-listed")
        w.key(wc.VK_RIGHT)
        frame(w, 208, 155, GREEN, "02-current")
        save(w, member, target, second, original)
        w.wait_for("相片.png", Access.ENTRY)
    saved(profile, original, before, member, target, second, result)
    result.update(browser_member="相片.png", current_frame_verified=True)


def mixed(exe, root, out, result):
    directory, profile = setup(exe, root)
    member = "public.txt"
    original = sample(directory, "mixed.zip", {member: TEXT})
    # Same opt-in fixture as workbench_scope.mixed. This local value protects
    # one unrelated sibling and is never supplied during the extraction.
    known = secrets.token_hex(14)
    sibling = root/"private.txt"
    private = b"unrelated private sibling"
    sibling.write_bytes(private)
    with launch(exe, [original], profile, out, result) as w:
        w.wait_for(member, Access.ENTRY)
        w.button("添加", Access.BUTTON)
        add_source(w, sibling)
        w.button("为新写入的文件设置密码")
        type_known(w, "密码", known)
        type_known(w, "确认密码", known)
        w.button("添加", Access.BUTTON)
        w.wait_for(sibling.name, Access.ENTRY)
    checked(profile, known, False)
    with zipfile.ZipFile(original) as z:
        require(z.getinfo(sibling.name).flag_bits & 1, "Sibling is not encrypted")
        require(not z.getinfo(member).flag_bits & 1 and z.read(member) == TEXT,
                "Expected a public intact text member")
    before = original.read_bytes()
    target = directory/member
    with launch(exe, [original], profile, out, result) as w:
        open_readonly(w, member)
        has(w, "青栀设计")
        plain(w)
        w.shot("01-public")
        save(w, member, target, TEXT, original)
        w.wait_for(sibling.name, Access.ENTRY)
    checked(profile, known, False)
    require(sibling.read_bytes() == private, "Unrelated source changed")
    saved(profile, original, before, member, target, TEXT, result)
    result.update(mixed=True, public_only=True, no_credential_at_extraction=True)


if __name__ == "__main__":
    raise SystemExit(main({"nested": nested, "custom": custom, "image": image, "mixed": mixed}))
