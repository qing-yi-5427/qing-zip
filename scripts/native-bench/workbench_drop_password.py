"""Smart intake at the registered private OLE target with a header-protected archive.

Use one synthetic, known password via stdin and the normal password field.
No global input, real credentials, clipboard, or capture of populated fields.
"""
from functools import partial
import json
import secrets
import subprocess

import win32con as wc

from build_drop_fixture import verify
from host import digest, environment
from workbench import Access, ROOT, TEXT, main, require, until
from workbench_drop import BOOK, OPEN, drop, fixtures
from workbench_sessions import tabs
from workbench_vault import checked, launch, protected, type_known


LOCKED = "清单.7z"
MEMBER = "入库明细.txt"
BROKEN = "wrong password.7z"
REASON = "需要密码，继续后可输入。"


def build(exe, root, inputs, known):
    member = root / MEMBER
    member.write_bytes(TEXT)
    builder = root / "builder"
    command = [exe.with_name("qzip.exe"), "create", inputs / LOCKED, member,
               "--format", "7z", "--header-encryption", "--password-stdin"]
    response = subprocess.run(command, input=(known + "\n").encode(), timeout=60,
                              cwd=root, env=environment(builder, False, {}),
                              capture_output=True, creationflags=subprocess.CREATE_NO_WINDOW)
    require(response.returncode == 0 and (inputs / LOCKED).is_file()
            and known.encode() not in response.stdout + response.stderr, "Cannot build archive")
    checked(builder, known, False)


def review(w, names):
    labels = set()

    def routed():
        nonlocal labels
        labels = {n.name for n in w.ax.snapshot()}
        return "选择处理方式" in labels or "需要密码" in labels

    until(routed, "No intake decision")
    # Only take a screenshot before entering any secret. Keep named decisions
    # instead of logging raw accessibility values from a password surface.
    seen = [title for name in names for action in ("打开", "跳过", "压缩", "深度解压")
            if (title := action + "    " + name) in labels]
    w.record["decision"] = {"prompt": "需要密码" in labels, "rows": seen}
    w.shot("01-intake")
    return labels


def exercise(kind, exe, root, out, result):
    require(root.resolve(strict=True) == root and root.name.startswith("qing-native-")
            and root.is_relative_to((ROOT / "evidence").resolve()) and not any(root.iterdir()),
            "Expected fresh private ordinary storage")
    result["fixture"] = verify(exe)
    inputs = fixtures(root)
    profile = inputs.parent
    known = secrets.token_hex(16)
    if kind == "broken":
        (inputs / BROKEN).write_bytes(b"Ordinary non-archive contents.\r\n")
        names = [BROKEN, BOOK]
    else:
        build(exe, root, inputs, known)
        names = [LOCKED] if kind in ("single", "cancel") else [LOCKED, BOOK]
    before = {name: digest(inputs / name) for name in names}
    with launch(exe, [], profile, out, result) as w:
        w.wait_for(OPEN, Access.BUTTON)
        drop(w, names)
        labels = review(w, names)
        if BOOK in names:
            require("选择处理方式" in labels and "打开    " + BOOK in labels, "Missing peer")
            if kind == "broken":
                require("跳过    " + BROKEN in labels, "Filename mistaken for a password error")
            else:
                require("打开    " + LOCKED in labels, "Protected archive was skipped")
                # The selected detail exposes the reason and the full
                # resolved path in one accessibility element.
                require(any(REASON in label for label in labels), "Missing password guidance")
                if kind == "skip":
                    w.button("跳过", Access.BUTTON)
                    w.wait_for("跳过    " + LOCKED)
                    w.shot("02-skip")
            w.button("继续", Access.BUTTON)
        else:
            require("需要密码" in labels, "Header-protected input was skipped")
        if kind in ("broken", "skip"):
            w.wait_for("首页.txt", Access.ENTRY)
            w.absent("需要密码")
            tabs(w, [BOOK])
        else:
            w.wait_for("需要密码")
            w.wait_for("密码", Access.EDIT)
            w.absent(MEMBER)
            if kind == "cancel":
                w.key(wc.VK_ESCAPE)
                w.wait_for(OPEN, Access.BUTTON)
                w.absent("需要密码")
                tabs(w, [])
            else:
                type_known(w, "密码", known)
                w.button("继续", Access.BUTTON)
                tabs(w, names)
                if kind == "mixed":
                    w.button(LOCKED, Access.TAB)
                w.wait_for(MEMBER, Access.ENTRY)
                w.absent("需要密码")
        w.shot("03-result")
    checked(profile, known, False)
    require(known not in json.dumps(result), "Unexpected credential in report")
    require(before == {name: digest(inputs / name) for name in names}, "Original changed")
    require(not any(inputs.rglob(MEMBER)), "Unexpected extraction")
    result.update(sources=before, password_saved=False, ordinary_drop=True)


if __name__ == "__main__":
    raise SystemExit(main({k: protected(partial(exercise, k))
                           for k in ("single", "mixed", "skip", "cancel", "broken")}))
