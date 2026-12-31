"""M03: read both existing parent tabs after an explicit nested ZIP writeback.

Use ordinary temporary ZIPs on a private desktop. Never refresh, reopen a
parent, extract files or invoke an external editor or any shell operation.
"""
from hashlib import sha256
from io import BytesIO
import zipfile
from zlib import crc32

import win32con as wc

from workbench import Access, ROOT, TEXT, launch, main, require, until
from workbench_sessions import layers, open_layers, rename, tabs


TABS = ["outer.zip", "middle.zip", "inner.zip"]
DIRTY = "inner.zip 有尚未写回的修改"
STALE = "归档已变更，刷新后再操作"
RENAMED = "reviewed-report-2026-12-30-final.txt"
COMMENT = b"Reviewed the two original entries for the December delivery. Keep the attached report."


def read_child(data, name, peer, payload, comment=b""):
    with zipfile.ZipFile(BytesIO(data)) as z:
        names = z.namelist()
        require(len(names) == 2 and set(names) == {name, peer}, f"Unexpected members: {names}")
        require(z.comment == comment, "Unexpected ZIP comment")
        require(z.read(peer) == payload, f"Changed sibling {peer}")
        # ZipFile.read checks each member against its stored CRC.
        return z.read(name)


def inspect_chain(data, document="old.txt", comment=b""):
    middle = read_child(data, "middle.zip", "first.txt", b"outer")
    inner = read_child(middle, "inner.zip", "second.txt", b"keep")
    body = read_child(inner, document, "sibling.bin", b"unchanged", comment)
    require(body == TEXT, "Edited document contents changed")
    return {"middle.zip": middle, "inner.zip": inner}


def properties(w, sample, owner, member, data, shot):
    w.button(owner, Access.TAB)
    w.wait_for(member, Access.ENTRY)
    w.absent(STALE)
    w.button(member, Access.ENTRY)
    w.button("选中项的更多操作", Access.BUTTON)
    w.button("属性", Access.MENU)
    w.wait_for("所选项目属性")
    w.wait_for("压缩包路径  " + str(sample) if owner == sample.name else "内层压缩包  " + owner)
    w.wait_for("包内路径  " + member)
    w.wait_for("文件  1 个文件，0 个显式文件夹")
    w.wait_for(f"已知大小  {len(data)} 字节")
    crc = f"{crc32(data):08X}"
    labels = [item.name for item in w.ax.snapshot() if item.name.startswith("CRC  ")]
    require([label.upper() for label in labels] == ["CRC  " + crc],
            f"{owner}: expected CRC {crc} for {member}, saw {labels}")
    w.shot(shot)
    w.key(wc.VK_ESCAPE)
    w.wait_for(member, Access.ENTRY)
    tabs(w, TABS)
    return dict(owner=owner, member=member, bytes=len(data), crc32=crc,
                sha256=sha256(data).hexdigest())


def comment_inner(w):
    w.button("压缩包更多操作", Access.BUTTON)
    w.button("压缩包注释…", Access.MENU)
    w.wait_for("ZIP 注释")
    w.wait_for("压缩包  inner.zip")
    require(w.wait_for("注释", Access.EDIT).focus, "No focus in the ZIP comment")
    w.input.text(COMMENT.decode("ascii"))
    w.key(wc.VK_END)
    w.button("保存", Access.BUTTON)
    w.wait_for(DIRTY)
    w.wait_for("old.txt", Access.ENTRY)


def check(exe, root, out, result, *, edit_comment):
    require(root.name.startswith("qing-native-") and root.resolve(strict=True) == root
            and root.is_relative_to((ROOT/"evidence").resolve()) and not any(root.iterdir()),
            "Expected a new empty workbench fixture under evidence")
    sample, original = layers(root)
    profile = root/"profile"
    before = inspect_chain(original)
    document = "old.txt" if edit_comment else RENAMED
    result.update(initial=sha256(original).hexdigest(), before=[], after=[])
    with launch(exe, [sample], profile, out, result) as w:
        open_layers(w)
        result["before"].append(properties(w, sample, "outer.zip", "middle.zip",
                                           before["middle.zip"], "01-outer"))
        result["before"].append(properties(w, sample, "middle.zip", "inner.zip",
                                           before["inner.zip"], "02-middle"))
        w.button("inner.zip", Access.TAB)
        w.wait_for("old.txt", Access.ENTRY)
        if edit_comment:
            comment_inner(w)
        else:
            rename(w, "old.txt", document)
        w.absent(STALE)
        tabs(w, TABS)
        w.shot("03-unsaved")
        w.button("压缩包更多操作", Access.BUTTON)
        w.button("保存到外层", Access.MENU)
        w.wait_for("文件  inner.zip")
        w.wait_for("所在压缩包  " + str(sample) + " › middle.zip")
        w.wait_for("逐层写回", Access.BUTTON)
        w.absent("下列改动也会写回。若只保留当前文件，请返回并另存副本。")
        w.shot("04-confirm")
        require(sample.read_bytes() == original, "Outer ZIP changed before explicit writeback")
        w.button("逐层写回", Access.BUTTON)
        until(lambda: sample.read_bytes() != original, "No outer ZIP writeback", 60)
        tabs(w, TABS)
        w.absent(DIRTY)
        w.absent("middle.zip 有尚未写回的修改")
        published = sample.read_bytes()
        after = inspect_chain(published, document, COMMENT if edit_comment else b"")
        if edit_comment:
            expected = before["inner.zip"][:-2] + len(COMMENT).to_bytes(2, "little") + COMMENT
            require(after["inner.zip"] == expected, "Comment update altered the inner ZIP body")
        for member, data in after.items():
            old = before[member]
            require((len(old), crc32(old)) != (len(data), crc32(data)),
                    f"Fixture would not distinguish a stale listing for {member}")
        result["published"] = sha256(published).hexdigest()
        # Change inspection order to cover either ancestor being visited first.
        order = [("middle.zip", "inner.zip"), ("outer.zip", "middle.zip")]
        if edit_comment:
            order.reverse()
        for i, (owner, member) in enumerate(order, 5):
            result["after"].append(properties(w, sample, owner, member, after[member],
                                              f"{i:02d}-updated-{owner[:-4]}"))
        w.button("inner.zip", Access.TAB)
        w.wait_for(document, Access.ENTRY)
        if not edit_comment:
            w.absent("old.txt")
        tabs(w, TABS)
        w.shot("07-inner")
    require(sample.read_bytes() == published and set(root.iterdir()) == {sample, profile},
            "Inspecting parent properties or exiting changed the published files")
    result.update(verified_levels=3, manual_refresh=False, published_after_confirmation=True)


def comment(exe, root, out, result):
    check(exe, root, out, result, edit_comment=True)


def rename_member(exe, root, out, result):
    check(exe, root, out, result, edit_comment=False)


if __name__ == "__main__":
    raise SystemExit(main({"comment": comment, "rename_member": rename_member}))
