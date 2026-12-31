"""Check the shared add preference through two windows in one private Job.

Use only the generated ZIP and ordinary text files from the sync fixture.
Never start a transfer, authorize a deletion or commit an update.
"""
from contextlib import contextmanager
from functools import partial
import time

import win32con as wc
import win32gui

from creation_controls import read_prefs
from workbench import Access, launch, main, require, until
from workbench_add import begin, source
from workbench_focus_windows import FILES, auxiliary, row, selected
from workbench_sync_review import (
    APPROVE, CHECK, CHECKBOX, REVIEW, back, checked, fixtures, identity, intact, removed, start,
)
from workbench_tool_return import private


DRAFT = "尽量保留来源文件的访问时间"
PANE = "保留来源访问时间"


def expect(w, label, enabled):
    w.wait_for(label, CHECKBOX)

    def matches():
        # Read the current UIA toggle state without activating the window.
        selected(w, {label: int(enabled)})
        return True

    until(matches, f"Checkbox did not reflect {label}={enabled}", timeout=4)


def persisted(profile):
    until(lambda: read_prefs(profile).get("addPreserve") is True,
          "Shared add preference did not reach the isolated profile", timeout=5)


@contextmanager
def windows(exe, root, out, result, *, enabled):
    profile = root / "profile"
    with launch(exe, [root / "sync.zip"], profile, out, result) as w:
        private(w, exe, profile)
        w.wait_for("keep.txt", Access.ENTRY)
        w.key(wc.VK_F6)
        with auxiliary(w, FILES) as files:
            row(files, "左", "keep.txt")
            files.button(row(files, "右", "docs"), Access.ENTRY)
            files.wait_for("添加到压缩包", Access.BUTTON)
            expect(files, PANE, enabled)
            # The driver posts messages to private windows without changing
            # the host foreground window. Return keyboard focus to the owner
            # before testing a real source editor in that window.
            for target, notice in ((files, wc.WA_INACTIVE), (w, wc.WA_ACTIVE)):
                target.app.check(target.hwnd)
                win32gui.PostMessage(target.hwnd, wc.WM_ACTIVATE, notice, 0)
                w.record["actions"].append(["notice", notice])
            time.sleep(max(.12, w.functional_delay))
            yield w, files
            w.key(wc.VK_ESCAPE)
            w.absent(DRAFT)
            w.wait_for("keep.txt", Access.ENTRY)
            expect(files, PANE, True)


def review_cancel(w, files, root, result):
    start(w, root)
    expect(w, DRAFT, False)
    w.shot("01-older-draft")
    files.button(PANE, CHECKBOX)
    expect(files, PANE, True)
    persisted(root / "profile")
    files.shot("02-new-default")
    # The open draft still owns its original option. Reviewing it must
    # not publish that older value to this process or to the settings file.
    expect(w, DRAFT, False)
    w.button(CHECK, Access.BUTTON)
    w.wait_for(REVIEW)
    w.wait_for("将删除包内 1 项。提交时会再次核对来源与原包。")
    w.wait_for(APPROVE, CHECKBOX)
    require(checked(w) == 0, "Review preauthorized a deletion")
    leaf = removed("docs", "A").split("/")[-1]
    w.wait_for(leaf, Access.ENTRY)
    w.shot("03-unapproved")
    back(w)
    expect(w, DRAFT, False)
    expect(files, PANE, True)
    w.shot("04-unchanged-draft")
    result.update(reviewed=leaf, approval=False, older_draft_preserved=True)


def direct_toggle(w, files, root, result):
    begin(w)
    source(w, root / "docs")
    expect(w, DRAFT, False)
    files.shot("01-before")
    w.button(DRAFT, CHECKBOX)
    expect(w, DRAFT, True)
    # No activation, mouse input, F5 or resize on the auxiliary window
    # between the toggle and this check. A stale inactive view must fail.
    expect(files, PANE, True)
    persisted(root / "profile")
    files.shot("02-live-update")
    w.shot("03-before-cancel")
    result["live_before_cancel"] = True


def exercise(exe, root, out, result, action):
    inputs = fixtures(root)
    original = identity(root / "sync.zip")
    profile = root / "profile"
    result.update(original=original, inputs=inputs)
    try:
        with windows(exe, root, out, result, enabled=False) as (w, files):
            action(w, files, root, result)
            persisted(profile)
            intact(root, original, inputs, "A")
        require(read_prefs(profile).get("addPreserve") is True,
                "Cancelling the add or closing the windows reset the preference")
        intact(root, original, inputs, "A")
        with windows(exe, root, out, result, enabled=True) as (w, files):
            begin(w)
            expect(w, DRAFT, True)
            w.shot("05-reopened-draft")
            files.shot("06-reopened-panes")
        require(read_prefs(profile).get("addPreserve") is True, "Restart lost the preference")
        result.update(restarted=True, addPreserve=True)
    finally:
        intact(root, original, inputs, "A")
        result.update(archive_unchanged=True, inputs_unchanged=True)


CASES = {action.__name__: partial(exercise, action=action)
         for action in (review_cancel, direct_toggle)}


if __name__ == "__main__":
    raise SystemExit(main(CASES))
