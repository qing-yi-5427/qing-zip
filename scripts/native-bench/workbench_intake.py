"""Check native startup verbs in disposable profiles, never through the actual registry.

All actions target a private desktop and descendants of this run. Fixtures use
regular files only. Existing outputs are never replaced, recycled or opened.
The single fixture password is entered explicitly for each selected archive.
"""
from __future__ import annotations

import hashlib
import json
from pathlib import Path
import secrets
import zipfile

import win32con as wc

from host import environment
from workbench import Access, TEXT, archive, launch, main, require, same_archive, until
from workbench_retry import edited_destination
from workbench_vault import checked, launch as private_launch, protected, type_known
from workbench_windows import close, file_launch, forward, partial


def config(profile):
    return profile/"local/qing-zip/native/settings-v1.json"


def settings(profile, **preferences):
    environment(profile.resolve(), False, {})
    path = config(profile)
    path.parent.mkdir(parents=True, exist_ok=True)
    payload = json.dumps(dict(schema=1, preferences=preferences)).encode("utf8")
    path.write_bytes(payload)
    return payload


def proof(file):
    stat = file.stat()
    return (stat.st_dev, stat.st_ino, stat.st_mtime_ns, stat.st_size,
            hashlib.sha256(file.read_bytes()).hexdigest())


def data_dir(root):
    directory = root/"sources"
    directory.mkdir()
    return directory


def mixed(exe, root, out, result):
    """The first item affects the suggested name, never group membership."""
    for order in ("folder", "file"):
        folder = root/order/"设计稿"
        folder.mkdir(parents=True)
        child, sibling = folder/"方案.txt", folder.parent/"记录.txt"
        child.write_bytes(b"draft")
        sibling.write_bytes(TEXT)
        before = [proof(child), proof(sibling)]
        selected = [folder, sibling] if order == "folder" else [sibling, folder]
        args = ["--compress-files", *selected, sibling]
        with launch(exe, args, root/"profile", out, result) as w:
            w.wait_for("开始压缩", Access.BUTTON)
            w.wait_for("文件夹  设计稿")
            w.wait_for("文件  记录.txt")
            w.shot(f"01-{order}")
            require(not list(folder.parent.glob("*.zip")), "Started without confirmation")
            w.button("开始压缩", Access.BUTTON)
            w.wait_for("查看结果")
            w.shot(f"02-{order}")
        created = list(folder.parent.glob("*.zip"))
        require(len(created) == 1, f"Wrong group count for {order}")
        same_archive(created[0], {"设计稿/方案.txt": b"draft", "记录.txt": TEXT})
        require(before == [proof(child), proof(sibling)], "Source identity changed")
    result.update(orders=2, duplicate_ignored=True, exact_entries=True)


def limits(exe, root, out, result):
    """Both the COM sentinel and direct over-limit dispatch reject the whole selection."""
    folder = data_dir(root)
    item = folder/"原件.zip"
    item.write_bytes(archive({"不要提取.txt": TEXT}))
    before = proof(item)
    for verb in ("--selection-limit", "--compress-files", "--extract-here"):
        args = [verb] + ([] if verb == "--selection-limit" else [item] * 129)
        with launch(exe, args, root/"profile", out, result, accept_exit=True) as w:
            if verb == "--extract-here":
                w.wait_for("无法开始操作")
                w.absent("新建压缩包")
            else:
                w.wait_for("新建压缩包", Access.BUTTON)
            w.absent("开始压缩")
            w.shot("01"+verb)
            if verb != "--extract-here":
                w.button("新建压缩包", Access.BUTTON)
                w.wait_for("开始压缩", Access.BUTTON)
                w.wait_for("将要压缩的文件和文件夹拖到这里")
                w.absent(item.name)
                w.shot("02"+verb)
            w.key(wc.VK_ESCAPE)
            until(lambda: not w.app.alive(), "Cancel did not exit the rejected selection")
        require(list(folder.iterdir()) == [item] and proof(item) == before,
                "An over-limit launch altered the fixture")
    result.update(limit=128, fresh_forms=2, extraction_offered_creation=False, prefix_processed=False)


def recent(exe, root, out, result):
    folder = data_dir(root)
    files = [folder/f"项目-{i:02}.zip" for i in range(13)]
    for i, file in enumerate(files):
        file.write_bytes(archive({f"页-{i:02}.txt": TEXT}))
    before = [proof(f) for f in files]
    profile = root/"profile"
    with launch(exe, files, profile, out, result) as w:
        w.wait_for("页-12.txt", Access.ENTRY)
        w.shot("01-latest")
        forward(w, folder, [files[2].name, files[2].name])
        w.wait_for("页-02.txt", Access.ENTRY)
        w.shot("02-activated")
    paths = json.loads(config(profile).read_text(encoding="utf8"))["preferences"]["recent"]
    require(len(paths) == 12, "Recent list not bounded")
    require({Path(p).name for p in paths} == {p.name for p in files[1:]},
            "Recent list duplicated an activated tab or lost a loaded archive")
    require([proof(f) for f in files] == before, "Intake modified a source")
    require(Path(paths[0]).name == files[2].name, "Reopening did not promote the active tab")
    result.update(recent_count=12, opened_archives=13, existing_activated=True, duplicates=False,
                  reopened_moved_to_top=True)


def rev_groups(exe, root, out, result):
    """Only exercise intake decisions. Confirmation never starts recovery."""
    directory = data_dir(root)
    files = [directory/name for name in ("设计.part1.rev", "设计.part2.REV", "文稿.part1.rev")]
    for file in files:
        file.write_bytes(TEXT)
    before = {p.name: proof(p) for p in directory.iterdir()}
    profile = root/"profile"
    with launch(exe, files, profile, out, result) as w:
        w.wait_for("开始恢复", Access.BUTTON)
        warning = "还选中了其他组的恢复卷。这里只处理当前组，关闭后会依次核对其余组。"
        w.wait_for(warning)
        w.shot("01-first-family")
        w.key(wc.VK_ESCAPE)
        w.absent(warning)
        w.wait_for("开始恢复", Access.BUTTON)
        w.shot("02-second-family")
        w.key(wc.VK_ESCAPE)
        w.absent("开始恢复")
    with launch(exe, ["--compress-files", *files], profile, out, result, accept_exit=True) as w:
        w.wait_for("开始压缩", Access.BUTTON)
        w.absent("开始恢复")
        w.shot("03-explicit-compression")
        w.key(wc.VK_ESCAPE)
        until(lambda: not w.app.alive(), "Creating a REV archive did not cancel")
    require({p.name: proof(p) for p in directory.iterdir()} == before,
            "Cancelling REV actions changed an input")
    result.update(volumes=3, recovery_reviews=2, starts=0, compression_preserved=True)


FIRST, SECOND, SAVED = "冲突.txt", "第二项.txt", b"existing file"
NORMAL = "同名文件 停止并提示"
RENAME = "为新文件改名"


def collision(root):
    directory = data_dir(root)
    first, other, existing = directory/"甲.zip", directory/"乙.zip", directory/FIRST
    first.write_bytes(archive({FIRST: TEXT}))
    other.write_bytes(archive({SECOND: b"next"}))
    existing.write_bytes(SAVED)
    return first, other, existing


def blocked(w, first):
    w.wait_for("重试", Access.BUTTON)
    require(not (first.parent/SECOND).exists(), "Next operation overtook failed extraction")


def dismiss(w, count=1):
    w.key(wc.VK_ESCAPE)
    w.wait_for(f"队列已暂停  ·  等待 {count} 项")
    w.wait_for("管理队列", Access.BUTTON)


def extracted(directory):
    until(lambda: (directory/SECOND).read_bytes() == b"next", "Second operation did not finish")


def queue_skip(exe, root, out, result):
    first, other, existing = collision(root)
    before = [proof(f) for f in (first, other, existing)]
    profile = root/"profile"
    original = settings(profile, closeAfter=True)
    with launch(exe, ["--extract-here", first, first, other], profile, out, result) as w:
        blocked(w, first)
        w.shot("01-failed")
        dismiss(w)
        w.wait_for("跳过并继续")
        w.shot("02-held")
        close(w.app, w.hwnd)
        w.wait_for("清空等待项并退出")
        w.shot("03-confirm-exit")
        w.button("返回队列")
        w.wait_for("跳过并继续")
        require(not (other.parent/SECOND).exists(), "Returning from exit started a waiting task")
        w.button("跳过并继续")
        extracted(first.parent)
        w.wait_for("查看结果")
        w.shot("04-complete", settle=.45)
    require([proof(f) for f in (first, other, existing)] == before, "Source or conflict changed")
    require(config(profile).read_bytes() == original, "Shell launch persisted preferences")
    result.update(sources_intact=True, existing_unchanged=True, duplicates_removed=True,
                  exit_cancelled=True, interrupted_invocation_stayed_open=True)


def queue_remove(exe, root, out, result):
    first, other, existing = collision(root)
    directory = first.parent
    drop = directory/"丙.zip"
    last = directory/"丁.zip"
    drop.write_bytes(archive({"removed.txt": b"must never appear"}))
    last.write_bytes(archive({"last.txt": b"last"}))
    sources = (first, other, existing, drop, last)
    before = [proof(f) for f in sources]
    args = ["--extract-here", first, other, drop, last]
    with launch(exe, args, root/"profile", out, result) as w:
        blocked(w, first)
        dismiss(w, 3)
        w.button("管理队列", Access.BUTTON)
        w.wait_for(f"移出 2 · {drop.name}  —  {drop}")
        w.shot("01-queue")
        w.key(wc.VK_ESCAPE)
        w.wait_for("队列已暂停  ·  等待 3 项")
        w.button("管理队列", Access.BUTTON)
        w.button(f"移出 2 · {drop.name}  —  {drop}")
        w.wait_for("队列已暂停  ·  等待 2 项")
        w.button("管理队列", Access.BUTTON)
        w.wait_for(f"移出 1 · {other.name}  —  {other}")
        w.wait_for(f"移出 2 · {last.name}  —  {last}")
        w.key(wc.VK_ESCAPE)
        w.button("跳过并继续")
        extracted(directory)
        until(lambda: (directory/"last.txt").read_bytes() == b"last", "Last archive lost")
        w.wait_for("查看结果")
        w.shot("02-finished")
    require([proof(f) for f in sources] == before, "An original or conflict changed")
    require(set(directory.iterdir()) == {*sources, directory/SECOND, directory/"last.txt"},
            "Removed archive ran or an unexpected file was created")
    result.update(removed=1, extracted=2, sources_intact=True)


def queue_keyboard(exe, root, out, result):
    first, other, existing = collision(root)
    waiting = [other]
    for i in range(2, 13):
        path = first.parent/f"项目{i:02}"/other.name
        path.parent.mkdir()
        path.write_bytes(archive({f"item{i}.txt": bytes([i])}))
        waiting.append(path)
    before = {p: proof(p) for p in (first, existing, *waiting)}
    with launch(exe, ["--extract-here", first, *waiting], root/"profile", out, result) as w:
        blocked(w, first)
        dismiss(w, len(waiting))
        w.button("管理队列", Access.BUTTON)
        w.key(wc.VK_END)
        w.key(wc.VK_UP)
        w.wait_for(f"移出 12 · {other.name}  —  {waiting[-1]}")
        w.shot("01-end")
        w.key(wc.VK_RETURN)
        w.wait_for("队列已暂停  ·  等待 11 项")
        w.button("管理队列", Access.BUTTON)
        w.key(wc.VK_END)
        w.key(wc.VK_UP)
        w.wait_for(f"移出 11 · {other.name}  —  {waiting[-2]}")
        w.absent(f"移出 12 · {other.name}  —  {waiting[-1]}")
        w.key(wc.VK_HOME)
        w.wait_for(f"移出 1 · {other.name}  —  {other}")
        w.shot("02-home")
        w.key(wc.VK_END)
        w.key(wc.VK_RETURN)
        w.absent("管理队列")
        w.wait_for("详情", Access.BUTTON)
    require({p: proof(p) for p in first.parent.rglob("*") if p.is_file()} == before,
            "Keyboard action changed a source or unexpectedly started an extraction")
    result.update(same_name=len(waiting), removed=1, cleared=11, sources_intact=True)


def queue_clear(exe, root, out, result):
    first, other, existing = collision(root)
    third = other.parent/"丙.zip"
    third.write_bytes(archive({"第三项.txt": b"still waiting"}))
    args = ["--extract-here", first, other, third]
    before = {p.name: proof(p) for p in first.parent.iterdir()}
    with launch(exe, args, root/"profile", out, result) as w:
        blocked(w, first)
        dismiss(w, 2)
        w.shot("01-two")
        w.button("管理队列", Access.BUTTON)
        w.button("清空等待项")
        w.absent("跳过并继续")
        w.absent("清空等待项")
        w.wait_for("详情", Access.BUTTON)
        w.shot("02-cleared")
    require({p.name: proof(p) for p in first.parent.iterdir()} == before,
            "Clearing the queue extracted or removed a file")
    result.update(removed=2, writes=0, retained_receipt=True)


def scroll_button(w, name, role=None):
    """Find long-sheet controls by automation name, scrolling inner content as needed."""
    for _ in range(12):
        _, _, width, height = w.app.info(w.hwnd)["client"]
        matches = [i for i in w.ax.snapshot() if i.name == name and (role is None or i.role == role)]
        require(len(matches) <= 1, f"Multiple targets named {name}")
        if matches:
            left, top, right, bottom = matches[0].rect
            if (0 <= left < right <= width and 53*w.input.scale <= top < bottom
                    <= height-55*w.input.scale):
                w.button(name, role)
                return
        w.wheel(1)
    raise TimeoutError(f"Could not reach {name}")


def review(w, policy=RENAME):
    scroll_button(w, NORMAL)
    w.button(policy, Access.MENU)
    w.button("重试", Access.BUTTON)
    w.wait_for("同名文件核对")


def queue_rename(exe, root, out, result):
    first, other, existing = collision(root)
    original = [proof(f) for f in (first, other, existing)]
    with launch(exe, ["--extract-here", first, other], root/"profile", out, result) as w:
        blocked(w, first)
        # Preview only. Never activate the replace button, even for disposable data.
        review(w, "核对后替换，仅限本次")
        w.wait_for("确认替换", Access.BUTTON)
        labels = [i.name for i in w.ax.snapshot()]
        for key in ("包内版本", "已有版本", "目标位置"):
            require(any(label.startswith(key+"  ") for label in labels), f"Missing comparison: {key}")
        w.shot("01-preview-only")
        w.key(wc.VK_ESCAPE)
        w.wait_for("重试", Access.BUTTON)
        scroll_button(w, "同名文件 核对后替换，仅限本次")
        w.button(RENAME, Access.MENU)
        w.button("重试", Access.BUTTON)
        w.wait_for(RENAME, Access.BUTTON)
        w.shot("02-rename")
        w.button(RENAME, Access.BUTTON)
        extracted(first.parent)
        w.wait_for("查看结果")
        w.shot("03-complete")
    require([proof(f) for f in (first, other, existing)] == original, "Source or conflict changed")
    additional = [p for p in first.parent.iterdir() if p not in (first, other, existing, first.parent/SECOND)]
    require(len(additional) == 1 and additional[0].read_bytes() == TEXT, "Rename lost an item")
    result.update(replace_cancelled=True, numbered=1, existing_unchanged=True, pending_completed=True)


def stale(exe, root, out, result, *, source):
    first, other, existing = collision(root)
    with launch(exe, ["--extract-here", first, other], root/"profile", out, result) as w:
        blocked(w, first)
        review(w)
        w.wait_for(RENAME, Access.BUTTON)
        w.shot("01-review")
        if source:
            first.write_bytes(archive({FIRST: b"revised fixture", "新增.txt": TEXT}))
        else:
            existing.write_bytes(b"new ordinary content since the review")
        # Compare with the exact bytes left by the intervening user edit.
        updated = {p.name: proof(p) for p in first.parent.iterdir()}
        w.button(RENAME, Access.BUTTON)
        blocked(w, first)
        w.shot("02-stale")
        dismiss(w)
        w.button("管理队列", Access.BUTTON)
        w.button(f"移出 1 · {other.name}  —  {other}")
        w.absent("管理队列")
    require({p.name: proof(p) for p in first.parent.iterdir()} == updated,
            "A stale confirmation was allowed to publish files")
    result.update(changed="archive" if source else "target", rejected=True, published=0)


def stale_target(exe, root, out, result):
    stale(exe, root, out, result, source=False)


def stale_source(exe, root, out, result):
    stale(exe, root, out, result, source=True)


def locked_fixture(exe, root, out, result, known):
    source = root/"保密"
    source.mkdir()
    (source/"内部.txt").write_bytes(TEXT)
    with private_launch(exe, ["--compress-folder", source], root/"profile", out, result) as w:
        w.button("设置密码")
        for field in ("密码", "确认密码"):
            type_known(w, field, known)
        w.button("开始压缩", Access.BUTTON)
        w.wait_for("查看结果")
    path = root/"保密.zip"
    with zipfile.ZipFile(path) as z:
        require(z.getinfo("保密/内部.txt").flag_bits & 1, "Password creation did not encrypt the file")
    require((source/"内部.txt").read_bytes() == TEXT, "Fixture source changed during creation")
    return path.read_bytes()


def session(exe, root, out, result, *, deep):
    known = secrets.token_hex(14)
    encrypted = locked_fixture(exe, root, out, result, known)
    directory = data_dir(root)
    first, other = directory/"甲.zip", directory/"乙.zip"
    first.write_bytes(archive({"压缩包.zip": encrypted, "外层.txt": b"outer"}) if deep else encrypted)
    other.write_bytes(archive({SECOND: b"next"}))
    before = [proof(f) for f in (first, other)]
    args = ["--quick-extract-keep" if deep else "--extract-here", first, other]
    profile = root/"profile"
    with private_launch(exe, args, profile, out, result) as w:
        w.wait_for("继续深度解压" if deep else "需要密码")
        w.shot("01-interrupted")
        dismiss(w)
        w.shot("02-queue")
        require(not list(directory.rglob(SECOND)), "A pending password advanced the queue")
        if deep:
            w.absent("跳过并继续")
            w.button("处理会话")
            w.wait_for("继续深度解压")
            w.ax.point("密码", Access.EDIT)
            require(w.wait_for("密码", Access.EDIT).focus, "Pending node password lost focus")
            w.input.text(known)
            w.button("继续或重新保存", Access.BUTTON)
        else:
            w.button("重试设置")
            w.button("输入密码", Access.BUTTON)
            w.wait_for("需要密码")
            require(w.wait_for("密码", Access.EDIT).focus, "Password input not focused")
            w.input.text(known)
            w.button("继续")
        until(lambda: len(list(directory.rglob(SECOND))) == 1, "Pending extraction did not resume")
        w.wait_for("查看结果")
        w.shot("03-completed")
    require([proof(f) for f in (first, other)] == before, "Protected archive changed")
    files = [f for f in directory.rglob("*") if f.is_file() and f not in (first, other)]
    expected = {"内部.txt": TEXT, SECOND: b"next"}
    if deep:
        expected["外层.txt"] = b"outer"
    require(len(files) == len(expected) and {f.name: f.read_bytes() for f in files} == expected,
            f"Unexpected extraction contents {[p.name for p in files]}")
    checked(profile, known, False)
    result.update(exact_outputs=len(expected), manual_password_submissions=1,
                  deep_node_resumed=deep, archives_unchanged=True)


def queue_password(exe, root, out, result):
    session(exe, root, out, result, deep=False)


def queue_deep(exe, root, out, result):
    session(exe, root, out, result, deep=True)


def active(exe, root, out, result, *, cancel):
    directory = data_dir(root)
    first, other = directory/"项目.zip", directory/"余项.zip"
    expected = {f"材料/{i:04}.txt": f"Item {i}\r\n".encode("ascii") for i in range(2000)}
    first.write_bytes(archive(expected))
    other.write_bytes(archive({SECOND: b"next"}))
    before = [proof(f) for f in (first, other)]
    with launch(exe, ["--extract-here", first, other], root/"profile", out, result) as w:
        w.wait_for("本项后暂停")
        w.button("取消" if cancel else "本项后暂停", Access.BUTTON)
        w.shot("01-requested")
        until(lambda: any(i.name == "队列已暂停  ·  等待 1 项" for i in w.ax.snapshot()),
              "Pause acknowledgement missing", timeout=30)
        w.shot("02-interrupted")
        require(not (directory/SECOND).exists(), "A waiting archive started before permission")
        if cancel:
            w.button("管理队列", Access.BUTTON)
            w.button(f"移出 1 · {other.name}  —  {other}")
            w.absent("管理队列")
        else:
            w.button("继续队列")
            extracted(directory)
            w.wait_for("查看结果")
        w.shot("03-finished")
    require([proof(f) for f in (first, other)] == before, "Queue altered a source")
    if cancel:
        require(not (directory/SECOND).exists(), "Cancellation extracted the waiting source")
        retained = [p for p in directory.rglob("*") if p.is_file() and p not in (first, other)]
        for file in retained:
            relative = file.relative_to(directory).as_posix()
            require(expected.get(relative) == file.read_bytes(), "Partial output not an exact member")
        require(len(retained) < len(expected), "Cancellation arrived after completion")
        result.update(cancelled=True, retained_exact_members=len(retained), waiting_not_written=True)
    else:
        outputs = {p.relative_to(directory).as_posix(): p.read_bytes()
                   for p in directory.rglob("*") if p.is_file() and p not in (first, other)}
        require(outputs == {**expected, SECOND: b"next"}, "Pause/resume produced unexpected bytes")
        result.update(paused_after_current=True, exact_outputs=len(outputs))


def smart_mixed(exe, root, out, result):
    directory = data_dir(root)
    first, second = directory/"资料.zip", directory/"文稿.zip"
    missing = directory/"已移动.zip"
    first.write_bytes(archive({"资料/原名.txt": TEXT}))
    second.write_bytes(archive({"文稿.txt": b"manual", "draft/a.txt": b"inner"}))
    before = [proof(first), proof(second)]
    profile = root/"profile"
    prefs = settings(profile, closeAfter=True)
    args = ["--smart-extract", first, missing, second]
    with launch(exe, args, profile, out, result) as w:
        w.wait_for("部分来源未能处理")
        require(any("已移动.zip" in i.name and "第 2 项" in i.name for i in w.ax.snapshot()),
                "The missing argument was not identified")
        w.shot("01-invalid")
        w.key(wc.VK_ESCAPE)
        w.wait_for("查看结果", Access.BUTTON)
        w.shot("02-complete")
    require(config(profile).read_bytes() == prefs and [proof(first), proof(second)] == before,
            "Shell smart extraction changed a source or its configuration")
    expected = {"资料/原名.txt": TEXT, "文稿/文稿.txt": b"manual", "文稿/draft/a.txt": b"inner"}
    outputs = {p.relative_to(directory).as_posix(): p.read_bytes()
               for p in directory.rglob("*") if p.is_file() and p not in (first, second)}
    require(outputs == expected, f"Smart directory mismatch: {list(outputs)}")
    result.update(retained_wrapper=True, projected_wrapper=True, rejected_argument=2,
                  complete=2, errors_stayed_visible=True)


def queue_keep_individual(exe, root, out, result):
    """Exercise consent reduction only. Isolated profiles always disable actual recycling."""
    directory = data_dir(root)
    first = directory / "当前.zip"
    expected = {f"file-{i:04}.txt": str(i).encode() for i in range(1500)}
    first.write_bytes(archive(expected))
    pending = [directory / f"等待{i}.zip" for i in range(1, 4)]
    for i, path in enumerate(pending):
        path.write_bytes(archive({f"item-{i}.txt": b"waiting"}))
    sources = [first, *pending]
    before = [proof(p) for p in sources]
    profile = root / "profile"
    require(environment(profile.resolve(), False, {})["QING_ZIP_ISOLATED"] == "1", "Not isolated")
    keep = [f"保留原包 {i} · {p.name}  —  {p}" for i, p in enumerate(pending, 1)]
    remove = [f"移出 {i} · {p.name}  —  {p}" for i, p in enumerate(pending, 1)]
    bulk = "等待项全部保留原包"
    with launch(exe, ["--quick-extract", *sources], profile, out, result) as w:
        w.button("本项后暂停", Access.BUTTON)
        until(lambda: any(i.name == "队列已暂停  ·  等待 3 项" for i in w.ax.snapshot()),
              "Queue did not pause", timeout=60)
        w.button("管理队列", Access.BUTTON)
        for name in [bulk, *keep, *remove]:
            w.wait_for(name)
        w.shot("01-original")
        w.button(keep[1])
        w.button("管理队列", Access.BUTTON)
        for name in [bulk, keep[0], keep[2], *remove]:
            w.wait_for(name)
        w.absent(keep[1])
        w.shot("02-single")
        w.button(bulk)
        w.button("管理队列", Access.BUTTON)
        for name in remove:
            w.wait_for(name)
        for name in [bulk, *keep]:
            w.absent(name)
        w.shot("03-all")
        w.key(wc.VK_ESCAPE)
        w.button("继续队列")
        until(lambda: len(list(directory.rglob("item-*.txt"))) == 3,
              "Queued outputs not found", timeout=45)
        w.wait_for("查看结果", Access.BUTTON)
    require(before == [proof(p) for p in sources], "An original changed")
    outputs = [p for p in directory.rglob("*") if p.is_file() and p not in sources]
    expected.update({f"item-{i}.txt": b"waiting" for i in range(3)})
    require(len(outputs) == len(expected) and {p.name: p.read_bytes() for p in outputs} == expected,
            "Queue outputs differ")
    result.update(kept_one=True, kept_all=True, exact_outputs=len(outputs))


def quick_default(exe, root, out, result):
    # The app explicitly short-circuits registration lookup and source removal
    # in the driver's isolated profile. Do not run this against an installation.
    directory = data_dir(root)
    path = directory/"多层.zip"
    path.write_bytes(archive({"内层.zip": archive({"说明.txt": TEXT}), "外层.txt": b"outer"}))
    before = proof(path)
    profile = root/"profile"
    require(environment(profile.resolve(), False, {})["QING_ZIP_ISOLATED"] == "1", "Not isolated")
    with launch(exe, ["--quick-extract", path], profile, out, result) as w:
        w.wait_for("查看结果", Access.BUTTON)
        w.shot("01-finished")
    require(proof(path) == before, "Isolated invocation altered its source")
    outputs = [p for p in directory.rglob("*") if p.is_file() and p != path]
    require(len(outputs) == 2 and {p.name: p.read_bytes() for p in outputs}
            == {"说明.txt": TEXT, "外层.txt": b"outer"}, "Missing deep output")
    result.update(isolated_keep=True, nested_contents=True)


def multiple_conflicts(exe, root, out, result):
    first, other, existing = collision(root)
    first.write_bytes(archive({FIRST: TEXT, "另一项.txt": TEXT, "新增.txt": b"draft"}))
    extra = first.parent/"另一项.txt"
    extra.write_bytes(b"second saved")
    original = [proof(f) for f in (first, other, existing, extra)]
    with launch(exe, ["--extract-here", first, other], root/"profile", out, result) as w:
        blocked(w, first)
        review(w)
        w.wait_for(RENAME, Access.BUTTON)
        require(any("包内    " in i.name and "已有    " in i.name for i in w.ax.snapshot()),
                "First conflict details were not immediately accessible")
        w.shot("01-review")
        w.button(RENAME, Access.BUTTON)
        extracted(first.parent)
        w.wait_for("查看结果", Access.BUTTON)
        w.shot("02-complete")
    require([proof(f) for f in (first, other, existing, extra)] == original,
            "A retained target or source was changed")
    rest = [p.read_bytes() for p in first.parent.iterdir() if p not in (first, other, existing, extra)]
    require(sorted(rest) == sorted([TEXT, TEXT, b"draft", b"next"]), "Conflict list lost outputs")
    result.update(conflicts=2, retained=2, additional_outputs=4)


def queue_pause(exe, root, out, result):
    active(exe, root, out, result, cancel=False)


def queue_cancel(exe, root, out, result):
    active(exe, root, out, result, cancel=True)


CASES = {fn.__name__: fn for fn in (
    mixed, limits, recent, rev_groups, file_launch, partial,
    queue_skip, queue_remove, queue_keyboard, queue_clear, queue_rename, stale_target, stale_source,
    queue_password, queue_deep, edited_destination, queue_pause, queue_cancel,
    smart_mixed, quick_default, queue_keep_individual, multiple_conflicts,
)}

# These two cases supply an ephemeral credential. They deliberately avoid
# capturing a failure while any credential might still be inside a field.
for _case in (queue_password, queue_deep):
    CASES[_case.__name__] = protected(_case)


if __name__ == "__main__":
    raise SystemExit(main(CASES))
