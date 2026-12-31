"""Confirm private image-preview navigation without reading any field value.

One local, known value protects two original, tiny PNG files. No clipboard
operation, external viewer, OS shortcut, failed-input trial or saved credential.
A populated field is never photographed. The success marker is the exact image
dimension label installed by the application after decoding the protected image.
"""
import secrets
import zipfile

import win32con as wc

from creation_controls import seed
from host import digest
from preview import BLUE, GREEN, RED, close, frame, has, open_readonly, png, sample
from workbench import Access, main, require, until
from workbench_add import source as add_source
from workbench_edit_menu import menu
from workbench_protected_fields import metadata
from workbench_vault import checked, launch, protected, type_known


PUBLIC = "public.png"
IMAGES = {"one.png": (224, 130, RED), "two.png": (272, 143, GREEN),
          PUBLIC: (214, 158, BLUE)}


def guard(w, profile):
    w.app.check(w.hwnd)
    require(w.app.profile == profile.resolve()
            and (profile/".qing-bench").read_bytes() == b"isolated-v1"
            and w.record["desktop"].startswith("QzBench") and not w.record["webview_instrumented"],
            "Expected a private native profile and desktop")


def create_pair(exe, root, profile, out, result, known):
    payload = {name: png(*shape) for name, shape in IMAGES.items()}
    path = sample(root, "images.zip", {PUBLIC: payload[PUBLIC]})
    siblings = [root / name for name in IMAGES if name != PUBLIC]
    for source in siblings:
        source.write_bytes(payload[source.name])
    with launch(exe, [path], profile, out, result) as w:
        guard(w, profile)
        w.wait_for(PUBLIC, Access.ENTRY)
        w.shot("00-public")
        w.button("添加", Access.BUTTON)
        for source in siblings:
            add_source(w, source)
        w.button("为新写入的文件设置密码")
        type_known(w, "密码", known)
        type_known(w, "确认密码", known)
        w.button("添加", Access.BUTTON)
        for source in siblings:
            w.wait_for(source.name, Access.ENTRY)
    checked(profile, known, False)
    with zipfile.ZipFile(path) as z:
        order = z.namelist()
        require(len(order) == len(IMAGES) and set(order) == set(IMAGES), "Unexpected ZIP members")
        for name in order:
            require(bool(z.getinfo(name).flag_bits & 1) == (name != PUBLIC),
                    "Unexpected protection scope")
        require(z.read(PUBLIC) == payload[PUBLIC], "Plain image changed")
    # Traverse the original ZIP order, starting just after the public frame.
    i = order.index(PUBLIC)
    return path, order[(i+1) % 3], order[(i+2) % 3]


def field_state(w, *, populated):
    # Only inspect public UIA metadata and the enabled bit of Select All.
    # Edit::All is enabled iff there is text. Do not activate a menu command.
    metadata(w, "密码", Access.EDIT, protected=True)
    state = menu(w, "密码", protected=True)
    require(state["全选"] is populated, "Unexpected password field state")
    w.key(wc.VK_ESCAPE)
    w.absent("全选")
    w.wait_for("密码", Access.EDIT)


def locked(w, name):
    w.wait_for(name)
    w.wait_for("使用密码预览", Access.BUTTON)
    until(lambda: any(i.name == "密码" and i.role == Access.EDIT and i.focus
                      for i in w.ax.snapshot()), "Expected an explicit password prompt")
    field_state(w, populated=False)
    require(all(" 像素" not in i.name for i in w.ax.snapshot()), "Unexpected image before confirmation")


def loaded(w, name):
    w.wait_for(name)
    width, height, _ = IMAGES[name]
    has(w, f"{width} × {height} 像素")
    field_state(w, populated=True)


def navigation(exe, root, out, result):
    known = secrets.token_hex(14)
    profile = root/"profile"
    seed(profile, openAfter=False, closeAfter=False, reduceMotion=True)
    path, first, second = create_pair(exe, root, profile, out, result, known)
    before = digest(path)
    with launch(exe, [path], profile, out, result) as w:
        guard(w, profile)
        w.wait_for(first, Access.ENTRY)
        w.shot("01-archive")
        open_readonly(w, first)
        locked(w, first)
        type_known(w, "密码", known)
        field_state(w, populated=True)
        w.button("下一张", Access.BUTTON)
        # The second field must be empty before supplying the same known
        # input. Abort on carryover without making a second submission.
        locked(w, second)
        type_known(w, "密码", known)
        w.button("使用密码预览", Access.BUTTON)
        loaded(w, second)
        w.button("上一张", Access.BUTTON)
        loaded(w, first)
        w.button("上一张", Access.BUTTON)
        w.wait_for(PUBLIC)
        w.absent("密码")
        w.absent("使用密码预览")
        frame(w, *IMAGES[PUBLIC], "02-plain")
        w.button("下一张", Access.BUTTON)
        locked(w, first)
        close(w, first)
        w.shot("03-closed")
    checked(profile, known, False)
    require(digest(path) == before, "Archive changed during preview")
    for name, shape in IMAGES.items():
        if name != PUBLIC:
            require((root/name).read_bytes() == png(*shape), "Source image changed")
    result.update(archive_sha256=before, unsubmitted_blocked=True, explicit_preview=True,
                  verified_transition=True, clear_after_public=True, input_values_recorded=False)


if __name__ == "__main__":
    raise SystemExit(main({"navigation": protected(navigation)}))
