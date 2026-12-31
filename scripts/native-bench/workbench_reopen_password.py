"""Known-password scope across ordinary and nested tabs in one private process.

Create one disposable archive using the engine's standard input. No password
is passed in arguments, persisted in the test report or captured on screen.
"""
from functools import partial
import json
import secrets
import subprocess

import win32con as wc

from host import digest, environment
from native_images import release_cli
from workbench import Access, ROOT, TEXT, archive, main, require, same_archive
from workbench_sessions import tabs
from workbench_vault import checked, launch, protected, type_known
from workbench_windows import forward

LOCKED = "private.7z"
NAME = "letter.txt"
OTHER = "peer.txt"
PROMPT = "需要密码"


def exercise(nested, exe, root, out, result):
    require(root.resolve(strict=True) == root and root.name.startswith("qing-native-")
            and root.is_relative_to((ROOT/"evidence").resolve()) and not any(root.iterdir()),
            "Expected a new empty evidence TEMP")
    known = secrets.token_hex(16)
    source = root/NAME
    source.write_bytes(TEXT)
    locked = root/LOCKED
    fixture, profile = root/"builder", root/"profile"
    cli = release_cli(exe)
    command = [cli, "create", locked, source, "--format", "7z", "--header-encryption",
               "--password-stdin"]
    require(known not in subprocess.list2cmdline(command), "Secret in fixture arguments")
    proc = subprocess.run(command, input=(known+"\n").encode(), timeout=45,
                          cwd=root, env=environment(fixture, False, {}),
                          capture_output=True, creationflags=subprocess.CREATE_NO_WINDOW)
    require(proc.returncode == 0 and locked.is_file(), "Could not prepare known private 7Z input")
    require(known.encode() not in proc.stdout + proc.stderr, "Unexpected builder output")
    checked(fixture, known, False)
    parent = root/"parent.zip"
    contents = {OTHER: b"separate unprotected entry"}
    if nested:
        contents[LOCKED] = locked.read_bytes()
    parent.write_bytes(archive(contents))
    before = {p.name: digest(p) for p in (source, locked, parent)}
    with launch(exe, [parent], profile, out, result) as w:
        w.wait_for(OTHER, Access.ENTRY)
        for turn in range(2):
            if nested:
                w.button(LOCKED, Access.ENTRY)
                w.submit()
            else:
                forward(w, root, [LOCKED])
            w.wait_for(PROMPT)
            w.wait_for("密码", Access.EDIT)
            w.absent(NAME)
            if turn:
                # Closing the previous tab must require user input again.
                # Dismiss without a second password submission.
                w.key(wc.VK_ESCAPE)
                w.wait_for(OTHER, Access.ENTRY)
                w.absent(PROMPT)
                tabs(w, [parent.name])
                w.shot("03-cancelled")
                break
            type_known(w, "密码", known)
            w.button("继续", Access.BUTTON)
            w.wait_for(NAME, Access.ENTRY)
            w.absent(PROMPT)
            tabs(w, [parent.name, LOCKED])
            w.shot("01-opened")
            w.key(wc.VK_F4)
            w.wait_for(OTHER, Access.ENTRY)
            tabs(w, [parent.name])
            w.absent(NAME)
            w.shot("02-closed")
    checked(profile, known, False)
    require(known not in json.dumps(result), "Unexpected credential in run data")
    require(before == {p.name: digest(root/p) for p in (source, locked, parent)},
            "Unexpected source change")
    same_archive(parent, contents)
    settings = profile/"local/qing-zip/native/settings-v1.json"
    recent = json.loads(settings.read_text(encoding="utf8"))["preferences"]["recent"]
    expected = {str(parent)} if nested else {str(locked), str(parent)}
    require(len(recent) == len(expected) and set(recent) == expected,
            "Private member path reached the recent list")
    result.update(nested=nested, verified=before, prompts=2, cancelled_second=True)


if __name__ == "__main__":
    raise SystemExit(main({"outer": protected(partial(exercise, False)),
                           "inner": protected(partial(exercise, True))}))
