"""Verify manual suffixes, duplicate notes and deliberate batch selection.

Only save synthetic values in a new isolated profile. Never read password field
values, reveal credentials, use a clipboard, start a batch or authenticate.
"""
import secrets

import win32con as wc

from workbench import Access, main, require, until
from workbench_batch import Batch, generate, unchanged
from workbench_focus_windows import characters
from workbench_vault import EMPTY, book, checked, database, launch, type_known

NOTE = "Project"
MANUAL = f"{NOTE} · 1"
ROWS = [f"{NOTE} · 2", f"{NOTE} · 3", MANUAL]


def rows(w, focus=None):
    def matches():
        snapshot = w.ax.snapshot()
        items = [i for i in snapshot if i.role == Access.ENTRY]
        return (not any(i.role == Access.EDIT for i in snapshot)
                and sorted(i.name for i in items) == sorted(ROWS)
                and [i.name for i in items if i.focus] == ([] if focus is None else [focus]))

    until(matches, "Public rows, visibility or keyboard selection differed", timeout=5)


def save_note(w, known, note, expected):
    w.button("添加", Access.BUTTON)
    type_known(w, "密码", known)
    w.button("添加备注")
    w.button("备注", Access.EDIT)
    # characters() records its text. Send public note labels through it only.
    characters(w, "备注", note)
    w.button("保存", Access.BUTTON)
    w.wait_for(expected, Access.ENTRY)


def prepare(exe, profile, out, result, values):
    with launch(exe, [], profile, out, result) as w:
        book(w)
        w.wait_for(EMPTY)
        # Exact duplicate note+value pairs are deduplicated. Two different
        # synthetic values exercise genuine note collisions without any auth.
        save_note(w, values[0], MANUAL, MANUAL)
        save_note(w, values[0], NOTE, NOTE)
        save_note(w, values[1], NOTE, ROWS[0])
        rows(w)
        w.shot("01-labels")
    for value in values:
        checked(profile, value, True)


def choose(b):
    b.button("设置本次密码", Access.BUTTON)
    b.wait_for("本次密码", Access.EDIT)
    b.button("密码本", Access.BUTTON)
    rows(b)
    b.submit()
    b.wait_for("请先选择一条密码。", Access.STATUS)
    rows(b)
    b.shot("02-no-default")
    b.key(wc.VK_DOWN)
    rows(b, ROWS[0])
    b.key(wc.VK_END)
    rows(b, ROWS[-1])
    b.key(wc.VK_ESCAPE)
    b.wait_for("本次密码", Access.EDIT)

    b.button("密码本", Access.BUTTON)
    rows(b)
    b.key(wc.VK_HOME)
    rows(b, ROWS[0])
    b.key(wc.VK_DOWN)
    rows(b, ROWS[1])
    b.shot("03-explicit")
    b.submit()
    b.absent(ROWS[1])
    require(b.wait_for("本次密码", Access.EDIT).focus, "Keyboard choice did not restore focus")

    b.button("密码本", Access.BUTTON)
    rows(b)
    b.button(MANUAL, Access.ENTRY)
    b.absent(MANUAL)
    require(b.wait_for("本次密码", Access.EDIT).focus, "Click did not restore focus")
    b.button("取消", Access.BUTTON)
    b.absent("本次密码")
    b.wait_for("设置本次密码", Access.BUTTON)


def labels(exe, root, out, result):
    profile = root/"profile"
    originals = generate(root, 1)
    values = [secrets.token_hex(14) for _ in range(2)]
    try:
        prepare(exe, profile, out, result, values)
        before = database(profile).read_bytes()
        # No automatic screenshot on failure, including in the second HWND.
        with launch(exe, [], profile, out, result) as w:
            w.button("批量处理")
            b = Batch(w)
            b.add(next(iter(originals)))
            choose(b)
            require(len(b.rows()) == 1, "Picker changed the source list")
            b.close()
        for value in values:
            checked(profile, value, True)
        require(database(profile).read_bytes() == before, "Picking a record rewrote the vault")
        unchanged(result, originals)
        result.update(labels=ROWS, implicit_choice_blocked=True, selection_reset=True,
                      input_focus_restored=True, unchanged_book=True)
    except Exception as error:
        message = str(error)
        for value in values:
            message = message.replace(value, "[redacted]")
        raise AssertionError(message) from None


if __name__ == "__main__":
    raise SystemExit(main({"labels": labels}))
