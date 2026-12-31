"""Deep extraction, resource limits and recoverable output on an isolated desktop.

The recovery test leaves the destructive confirmation with Back. It never
calls a shell verb, requests recycling, or edits a real user directory.
"""
from __future__ import annotations

import secrets

import win32con as wc

from workbench import Access, TEXT, archive, launch, main, require, same_tree, until
from workbench_batch import Batch, batch, generate, unchanged
import workbench_vault as vault


def configure(b, paths, recovery, count, prefix):
    for path in paths:
        b.add(path)
    b.button("深度解压")
    b.button("资源上限")
    b.wait_for("累计文件数", Access.EDIT)
    b.shot(prefix + "-defaults")
    b.field("累计文件数", count, 8)
    if recovery:
        b.field("恢复目录", recovery)
    b.shot(prefix + "-limits")
    b.button("完成")
    b.button("开始解压")
    b.wait_for("结束会话")
    require(any("待处理" in row for row in b.rows()), "Missing pending node")
    b.shot(prefix + "-paused")


def limited(exe, root, out, result):
    originals = generate(root, 3)
    recovery = root/"staged"
    with launch(exe, [], root/"profile", out, result) as w, batch(w) as b:
        configure(b, originals, recovery, 1, "01")
        staging = list(recovery.glob("deep-*"))
        require(len(staging) == 1, "Custom recovery location ignored")
        require(any(f.read_bytes() == b"A"*30 for f in staging[0].rglob("alpha.txt")),
                "Missing first verified file in recovery area")
        pending = [row for row in b.rows() if row.startswith("待处理")]
        require(len(pending) == 2, f"Unexpected pending members {pending}")
        b.button(pending[1], Access.ENTRY)
        b.shot("02-selected")
        b.button("选项")
        b.button("资源上限")
        b.field("累计文件数", 8, 5)
        b.absent("选择恢复目录")
        b.shot("03-raised")
        b.button("完成")
        b.button("继续")
        until(lambda: len([r for r in b.rows() if r.startswith("待处理")]) == 1,
              "Resume should advance precisely one selected node")
        remaining = [r for r in b.rows() if r.startswith("待处理")]
        require(remaining == [pending[0]], "Resume used another node")
        b.shot("04-one-left")
        b.button("继续")
        b.wait_for("新批次")
        b.shot("05-done")
    for i, path in enumerate(originals):
        same_tree(root/path.stem, {path.stem+".txt": bytes([65+i])*(30+i)})
    unchanged(result, originals)
    result.update(pending=2, resumed_second_then_first=True, custom_recovery=True, verified=3)


def containers(exe, root, out, result):
    # All nested fixtures are inert ZIPs of text. No third-party document or
    # executable is opened. Identical extensions force checking the contents.
    signatures = {
        "word.zip": ("[Content_Types].xml", "word/document.xml"),
        "mobile.zip": ("AndroidManifest.xml", "res/values/strings.xml"),
        "java.zip": ("META-INF/MANIFEST.MF",),
        "book.zip": ("mimetype", "META-INF/container.xml"),
    }
    protected = {leaf: archive({name: b"marker" for name in members})
                 for leaf, members in signatures.items()}
    plain = {"ordinary.txt": b"plain text"}
    path = root/"packages.zip"
    original = archive({**protected, "ordinary.zip": archive(plain)})
    path.write_bytes(original)
    with launch(exe, [], root/"profile", out, result) as w, batch(w) as b:
        b.add(path)
        b.button("深度解压")
        b.button("开始解压")
        b.wait_for("新批次")
        b.shot("01-protected")
        protected_rows = [r for r in b.rows() if r.startswith("保持完整")]
        require(all(any(name in row for row in protected_rows) for name in protected),
                f"Missing application container result {protected_rows}")
    outputs = {p.relative_to(root/"packages").as_posix(): p.read_bytes()
               for p in (root/"packages").rglob("*") if p.is_file()}
    require(protected.items() <= outputs.items(), "An application container was expanded")
    ordinary = {k: v for k, v in outputs.items() if k not in protected}
    require(len(ordinary) == 1 and next(iter(ordinary)).endswith("ordinary.txt")
            and list(ordinary.values()) == list(plain.values()), "Ordinary ZIP was not expanded")
    unchanged(result, {path: original})
    result.update(protected=list(protected), expanded=list(ordinary))


def reserve(exe, root, out, result):
    # Reserve a deliberately impossible amount; never allocate that much space.
    originals = generate(root, 1)
    with launch(exe, [], root/"profile", out, result) as w, batch(w) as b:
        b.add(next(iter(originals)))
        b.button("深度解压")
        b.button("资源上限")
        b.field("保留空间 (GiB)", 999999, 8)
        b.shot("01-reserve")
        b.button("完成")
        b.button("开始解压")
        b.wait_for("结束会话")
        b.shot("02-paused")
        pending = [row for row in b.rows() if row.startswith("待处理")]
        require(len(pending) == 1 and "空间不足" in pending[0] and not (root/"alpha").exists(),
                "Insufficient reserve did not hold the first item")
        b.button("选项")
        b.button("资源上限")
        b.field("保留空间 (GiB)", 1, 8)
        b.button("完成")
        b.button("继续")
        b.wait_for("新批次")
        b.shot("03-done")
    same_tree(root/"alpha", {"alpha.txt": b"A"*30})
    unchanged(result, originals)
    result.update(reserved_gib=[999999, 1], pending_before=pending, verified=1)


def retry_controls(b, recovery, saved):
    b.wait_for("重新保存")
    b.wait_for("恢复目录")
    b.absent("继续")
    b.absent("当前成员密码")
    locations = list(recovery.glob("deep-*"))
    require(len(locations) == 1, "Unexpected recovery directory count")
    until(lambda: any(f"已保存 {saved} 个文件。" in item.name
                      and f"恢复目录  {locations[0]}" in item.name
                      and "部分结果已保存" not in item.name
                      for item in b.ax.snapshot()), "Missing saved count or recovery path")
    rows = b.rows()
    require(not any(row.startswith("待处理") for row in rows),
            "Publish failure misreported as undecoded member")
    require(len(rows) == saved + 1 and rows[0].startswith("等待保存") and
            str(locations[0]) in rows[0], "Missing location for uncommitted data")
    b.absent("查看输出")
    if saved:
        require(rows[1].startswith("输出目录"), "Missing prior successful destination")
        b.button(rows[1], Access.ENTRY)
        b.wait_for("查看输出", Access.BUTTON)
        b.button(rows[0], Access.ENTRY)
        b.absent("查看输出")


def republish(exe, root, out, result):
    originals = generate(root, 1)
    profile = root/"profile"
    destination, retained = root/"intended", root/"kept"
    marker = b"unrelated regular file"
    destination.write_bytes(marker)
    with launch(exe, [], profile, out, result) as w, batch(w) as b:
        b.add(next(iter(originals)))
        b.button("深度解压")
        b.field("保存到", destination, len(str(root))+8)
        b.shot("01-target")
        b.button("开始解压")
        b.wait_for("结束会话")
        recovery = profile/"local/qing-zip/DeepRecovery"
        retry_controls(b, recovery, 0)
        b.shot("02-not-published")
        require(destination.read_bytes() == marker, "Existing destination file changed")
        require(any(f.read_bytes() == b"A"*30 for f in recovery.rglob("alpha.txt")),
                "Decoded content missing from recovery")
        destination.rename(retained)
        b.button("重新保存")
        b.wait_for("新批次")
        b.shot("03-published")
    same_tree(destination, {"alpha/alpha.txt": b"A"*30})
    require(retained.read_bytes() == marker, "Blocking file changed after retry")
    unchanged(result, originals)
    result.update(decoded_before_retry=True, blocking_file_preserved=True, verified=1)


def partial_publish(exe, root, out, result):
    originals = generate(root, 2)
    profile = root/"profile"
    recovery = profile/"local/qing-zip/DeepRecovery"
    destination, prior, kept = root/"intended", root/"saved", root/"kept"
    marker = b"ordinary placeholder"
    first = {"alpha/alpha.txt": b"A"*30}
    with launch(exe, [], profile, out, result) as w, batch(w) as b:
        for path in originals:
            b.add(path)
        b.button("深度解压")
        b.field("保存到", destination, len(str(root))+8)
        b.button("资源上限")
        b.field("累计文件数", 1, 8)
        b.button("完成")
        b.button("开始解压")
        b.wait_for("结束会话")
        b.shot("01-first-saved")
        same_tree(destination, first)
        # The batch is paused. Only move this scenario's verified output
        # directory to a new name in the same temporary root.
        require(destination.resolve().parent == root and not prior.exists(), "Unexpected output")
        destination.rename(prior)
        destination.write_bytes(marker)
        b.button("选项")
        b.button("资源上限")
        b.field("累计文件数", 8, 5)
        b.button("完成")
        b.button("继续")
        retry_controls(b, recovery, 1)
        b.shot("02-one-saved")
        require(destination.read_bytes() == marker, "Existing destination file changed")
        same_tree(prior, first)
        destination.rename(kept)
        prior.rename(destination)
        b.button("重新保存")
        b.wait_for("新批次")
        require(len(b.rows()) == 2 and all(row.startswith("输出目录") for row in b.rows()),
                "The outstanding save did not resolve to exactly two outputs")
        b.absent("重新保存")
        b.shot("03-both-saved")
    same_tree(destination, {**first, "beta/beta.txt": b"B"*31})
    require(kept.read_bytes() == marker, "Placeholder changed after retry")
    unchanged(result, originals)
    result.update(saved_before_retry=1, saved_after_retry=2, blocking_file_preserved=True)


def end(b):
    b.button("结束会话")
    b.wait_for("返回")
    b.button("结束会话")
    b.wait_for("新批次")


def marks(w):
    return sorted(i.name for i in w.ax.snapshot() if i.name.startswith("勾选 "))


def folders(exe, root, out, result):
    originals = generate(root)
    profile = root/"profile"
    recovery = profile/"local/qing-zip/DeepRecovery"
    with launch(exe, [], profile, out, result) as w:
        with batch(w) as b:
            configure(b, originals, None, 1, "01")
            w.button("工具箱")
            w.button("恢复目录")
            w.wait_for("返回继续处理")
            require(not marks(w), "The live session was offered for recycling")
            w.shot("02-active")
            w.button("返回继续处理")
            w.absent("返回继续处理")
            b.wait_for("继续")
            end(b)
            b.shot("03-retained")
            b.button("新批次")
            configure(b, originals, None, 1, "04")
            end(b)
        holds = sorted(recovery.glob("deep-*"))
        require(len(holds) == 2, "Expected two independent retained directories")
        for held in holds:
            require(any(f.read_bytes() == b"A"*30 for f in held.rglob("alpha.txt")),
                    "Verified staged result missing after ending session")
        w.button("恢复目录")
        w.wait_for("查看恢复目录")
        labels = marks(w)
        require(len(labels) == 2, f"Missing selectable recovery rows {labels}")
        w.shot("05-list")
        for label in labels:
            w.button(label)
        w.wait_for("回收所选（2）…")
        w.shot("06-both")
        w.button("回收所选（2）…")
        w.wait_for("移到回收站")
        w.shot("07-review-only")
        w.button("返回")
        w.wait_for("回收所选（2）…")
        w.shot("08-preserved")
        # Add an ordinary generated file to one test folder. Its previous
        # version must no longer be eligible, even after a second refresh.
        (holds[0]/"additional.txt").write_bytes(b"temporary fixture")
        w.button("刷新")
        w.wait_for("回收所选（1）…")
        require(len(marks(w)) == 1 and str(holds[1]) in marks(w)[0],
                "Altered recovery folder still selectable")
        w.shot("09-revoked")
        w.key(wc.VK_ESCAPE)
    with launch(exe, [], profile, out, result) as w:
        w.button("工具箱")
        w.button("恢复目录")
        w.wait_for("查看恢复目录")
        require(len(marks(w)) == 1, "Stale grant after relaunch")
        require(not any("回收所选" in n.name or "返回继续处理" in n.name for n in w.ax.snapshot()),
                "Restart applied a stale check or continuation")
        w.shot("10-restarted")
        w.key(wc.VK_ESCAPE)
    require(all(p.is_dir() for p in holds), "A retained folder disappeared")
    unchanged(result, originals)
    result.update(retained=2, multi_selection=True, changed_revoked=True,
                  active_owner=True, clean_restart=True, shell_recycle_executed=False)


def credentials(exe, root, out, result):
    known = secrets.token_hex(14)
    source = root/"sealed"
    source.mkdir()
    (source/"sample.txt").write_bytes(TEXT)
    with vault.launch(exe, ["--compress-folder", source], root/"creator", out, result) as w:
        w.button("设置密码")
        vault.type_known(w, "密码", known)
        vault.type_known(w, "确认密码", known)
        w.button("开始压缩")
        w.wait_for("查看结果")
    locked = (root/"sealed.zip").read_bytes()
    path = root/"bundle.zip"
    data = archive({"first.zip": locked, "second.zip": locked, "plain.txt": b"plain"})
    path.write_bytes(data)
    with vault.launch(exe, [], root/"profile", out, result) as w:
        w.button("批量处理")
        b = Batch(w)
        b.add(path)
        b.button("深度解压")
        b.button("开始解压")
        b.wait_for("当前成员密码")
        pending = [r for r in b.rows() if r.startswith("待处理")]
        require(len(pending) == 2 and all("密码" in r for r in pending),
                "The two encrypted inner archives were not held separately")
        b.shot("01-two-inner")
        vault.type_known(b, "当前成员密码", known)
        b.button(pending[1])
        b.button("继续")
        b.wait_for("当前成员密码")
        require(sum(r.startswith("待处理") for r in b.rows()) == 2,
                "Switching pending member reused another password")
        b.shot("02-password-scoped")
        vault.type_known(b, "当前成员密码", known)
        b.button("继续")
        until(lambda: sum(r.startswith("待处理") for r in b.rows()) == 1,
              "Expected exactly one remaining node")
        b.shot("03-remaining")
        b.button("跳过此项")
        b.wait_for("新批次")
        b.shot("04-skipped")
        b.close()
    payloads = [p.read_bytes() for p in (root/"bundle").rglob("*") if p.is_file()]
    require(sorted(payloads) == sorted([locked, TEXT, b"plain"]), "Skip lost or duplicated bytes")
    vault.checked(root/"profile", known, False)
    unchanged(result, {path: data})
    result.update(encrypted_nodes=2, recovered=1, retained_inner=1, secrets_persisted=False)


if __name__ == "__main__":
    raise SystemExit(main({case.__name__: case for case in
                           (limited, folders, credentials, containers, reserve, republish,
                            partial_publish)}))
