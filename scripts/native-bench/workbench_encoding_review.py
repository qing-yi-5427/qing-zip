"""Exercise ZIP code-page review on a private desktop and disposable plain files.

The only replacement here is a regular ZIP made by this process. Never start
an extraction, editing job, viewer, password operation or shell command.
"""
from __future__ import annotations

import hashlib

import win32con as wc

from browser import entries, only
from workbench import Access, archive, launch, main, require, until
from workbench_encodings import open_settings, sample

CHANGED = "压缩包已变化或无法确认版本。请刷新后重新选择。"


def candidate(w, codepage, example):
    prefix = f"CP {codepage} "
    choices = [i.name for i in w.ax.snapshot()
               if i.role == Access.BUTTON and i.name.startswith(prefix)]
    require(len(choices) == 1 and choices[0].endswith(example),
            f"Missing or incorrect sample for {prefix}: {choices}")
    w.button(choices[0], Access.BUTTON)
    w.wait_for(example, 50020)


def direct(exe, root, out, result):
    path = root/"direct.zip"
    names, _, original = sample(path, "cp949", "문서", 1)
    other = names[0].encode("cp949").decode("gbk")
    require(other != names[0], "The two examples must be different")
    with launch(exe, [path], root/"profile", out, result) as w:
        only(w, *names)
        open_settings(w)
        w.wait_for(names[0], 50020)
        w.shot("01-current")
        candidate(w, 936, other)
        w.wait_for("仅当前压缩包 简体中文 GBK")
        w.shot("02-gbk")
        candidate(w, 949, names[0])
        w.wait_for("仅当前压缩包 韩文")
        w.shot("03-korean")
        w.button("应用", Access.BUTTON)
        only(w, *names)
        open_settings(w)
        w.wait_for("仅当前压缩包 韩文")
        w.wait_for(names[0], 50020)
        w.button("取消", Access.BUTTON)
        only(w, *names)
    require(hashlib.sha256(path.read_bytes()).hexdigest() == original, "Source ZIP changed")
    result.update(original=original, confirmed=names, alternate=other)


def exercise_replacement(exe, root, out, result, at_apply):
    path, other = root/"displayed.zip", root/"new.zip"
    names, _, original = sample(path, "cp949", "문서", 1)
    alternate = names[0].encode("cp949").decode("cp437")
    replacement = archive({"replacement.txt": b"new regular ZIP"})
    with other.open("xb") as f:
        f.write(replacement)

    def replace_fixture():
        require(path.parent == other.parent == root and path != other, "Unexpected paths")
        require(hashlib.sha256(path.read_bytes()).hexdigest() == original, "Unexpected ZIP")
        other.replace(path)
        require(path.read_bytes() == replacement, "Unexpected replacement")

    with launch(exe, [path], root/"profile", out, result) as w:
        only(w, *names)
        if not at_apply:
            replace_fixture()
        open_settings(w)
        # Initial examples are sampled from the reviewed on-screen listing.
        w.wait_for(names[0], 50020)
        w.absent("replacement.txt")
        w.shot("01-current")
        w.button("仅当前压缩包 自动识别")
        w.button("OEM US", Access.MENU)
        if at_apply:
            w.wait_for(alternate, 50020)
            w.shot("02-reviewed")
            replace_fixture()
            w.button("应用", Access.BUTTON)
        until(lambda: any(CHANGED in i.name for i in w.ax.snapshot()),
              "Missing reason for refusing a stale ZIP")
        w.absent("replacement.txt")
        if at_apply:
            w.wait_for("未应用的编码  CP 437")
            w.wait_for("关闭详情，回到原标签页，在“压缩包更多操作”中刷新后再试。")
            w.absent("重试")
        else:
            require(not entries(w), "A failed preview retained old example rows")
            w.button("应用", Access.BUTTON)
            w.wait_for("仅当前压缩包 OEM US")
            require(not entries(w), "Apply accepted an unverified interpretation")
        w.shot("03-refused")
        w.key(wc.VK_ESCAPE)
        w.wait_for("压缩包更多操作", Access.BUTTON)
        only(w, *names)
        # A subsequent deliberate refresh must still accept the latest input.
        w.button("压缩包更多操作", Access.BUTTON)
        w.button("刷新", Access.MENU)
        only(w, "replacement.txt")
        open_settings(w)
        w.wait_for("仅当前压缩包 自动识别")
        w.wait_for("replacement.txt", 50020)
        w.shot("04-refreshed")
        w.button("取消", Access.BUTTON)
        only(w, "replacement.txt")
    require(path.read_bytes() == replacement, "The replacement ZIP changed")
    result.update(original=original, replacement=hashlib.sha256(replacement).hexdigest(),
                  refused_at="apply" if at_apply else "preview", ordinary_refresh=True)


def changed_before_preview(exe, root, out, result):
    exercise_replacement(exe, root, out, result, False)


def changed_before_apply(exe, root, out, result):
    exercise_replacement(exe, root, out, result, True)


if __name__ == "__main__":
    raise SystemExit(main({fn.__name__: fn for fn in
                           (direct, changed_before_preview, changed_before_apply)}))
