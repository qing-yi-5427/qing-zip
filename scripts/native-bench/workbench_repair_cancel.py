"""Run one isolated ZIP repair cancellation + same-window retry using workbench guards.

Default --cases descriptor_8m. Use descriptor_256m for optimized builds.
A missed cancellation window fails the probe. No input is directed to a visible desktop.
"""
import hashlib
import sys
import time
import zipfile

from workbench import Access, launch, main, require, until

MEMBER = "ordinary.txt"
BLOCK = b"normal payload\r\n" * 4096
PHASE = "正在逐项校验 ZIP 记录"


class Sequential:
    """Force the standard data descriptor used by ordinary streamed Store ZIPs."""

    def __init__(self, stream):
        self.write = stream.write
        self.flush = stream.flush


def sha(stream):
    return hashlib.file_digest(stream, "sha256").hexdigest()


def identity(path):
    state = path.stat()
    with path.open("rb") as data:
        digest = sha(data)
    return dict(size=state.st_size, sha256=digest, mtime_ns=state.st_mtime_ns,
                file_id=state.st_ino)


def verify(path, expected, size, *, streamed):
    with zipfile.ZipFile(path) as archive:
        require(archive.namelist() == [MEMBER], "Unexpected recovered member set")
        row = archive.getinfo(MEMBER)
        require(row.file_size == row.compress_size == size and
                row.compress_type == zipfile.ZIP_STORED and not row.flag_bits & 1,
                "Expected ordinary unencrypted Store data")
        if streamed:
            require(row.flag_bits & 8, "Expected a streaming data descriptor")
        with archive.open(MEMBER) as contents:
            require(sha(contents) == expected, "Member digest or CRC mismatch")


def sample(path, size):
    require(size in (8 << 20, 32 << 20, 256 << 20) and not size % len(BLOCK), "Unexpected sample size")
    expected = hashlib.sha256()
    with path.open("xb") as data, zipfile.ZipFile(Sequential(data), "w") as archive:
        member = zipfile.ZipInfo(MEMBER, date_time=(2024, 1, 1, 12, 0, 0))
        member.compress_type = zipfile.ZIP_STORED
        with archive.open(member, "w") as stream:
            for _ in range(size // len(BLOCK)):
                stream.write(BLOCK)
                expected.update(BLOCK)
    verify(path, expected.hexdigest(), size, streamed=True)
    return expected.hexdigest()


def state(w, path):
    controls = w.ax.snapshot()
    names = [i.name for i in controls]
    if f"路径  {path}" not in names or f"恢复 ZIP  ·  {path.name}" not in names:
        return None, None
    status = next((n for n in names if n.startswith("状态  ")), None)
    if status:
        return status, None
    buttons = [i for i in controls if i.name == "取消任务" and i.role == Access.BUTTON]
    if not (len(buttons) == 1 and buttons[0].enabled is True and
            any("正在恢复" in n and PHASE in n for n in names)):
        return None, None
    return None, buttons[0].rect


def cancel_running(w, path, result):
    deadline = time.monotonic() + 40
    while time.monotonic() < deadline:
        terminal, rect = state(w, path)
        if terminal:
            result.update(cancel_attempt="missed_before_click", actual_status=terminal)
            raise AssertionError(f"Repair settled before observable cancellation: {terminal}")
        if rect is None:
            time.sleep(.025)
            continue
        # No screenshot delay in this short window. Verify the exact PID,
        # ownership and button bounds twice before dispatch to that HWND.
        if state(w, path) != (None, rect):
            continue
        l, t, r, b = rect
        _, _, width, height = w.app.info(w.hwnd)["client"]
        require(0 <= l < r <= width and 0 <= t < b <= height, "Clipped cancel target")
        x, y = (l + r) / (2 * w.ax.scale), (t + b) / (2 * w.ax.scale)
        w.input.click(x, y)
        w.record["actions"].append(["取消任务", x, y])
        result.update(cancel_attempt="posted", observed_phase=PHASE, cancel_rect=rect)
        return
    raise TimeoutError("No observable active ZIP repair with a unique enabled cancel control")


def terminal(w, source, result, key, expected):
    def appeared():
        status, _ = state(w, source)
        if status:
            result[key] = status
        return status

    until(appeared, "Missing repair outcome", 75)
    require(result[key].startswith("状态  " + expected), f"Unexpected {key}: {result[key]}")


def case(mib):
    def run(exe, root, out, result):
        require(root.name.startswith("qing-native-") and root == root.resolve(),
                "Expected private application fixture")
        folder = root / "ordinary"
        folder.mkdir()
        source = folder / "cancel.zip"
        output = folder / "cancel - 已修复.zip"
        size = mib << 20
        digest = sample(source, size)
        original = identity(source)
        result.update(original=original, data_sha256=digest, member_bytes=size)
        with launch(exe, [source], root / "profile", out, result) as w:
            w.ax.request_enablement()
            w.wait_for(MEMBER, Access.ENTRY)
            w.button("压缩包更多操作", Access.BUTTON)
            w.button("修复 ZIP…", Access.MENU)
            w.wait_for("开始恢复", Access.BUTTON)
            w.shot("01-repair")
            w.button("开始恢复", Access.BUTTON)
            cancel_running(w, source, result)
            terminal(w, source, result, "cancel_status", "已取消")
            w.wait_for("原包  已保留")
            w.wait_for("调整恢复设置…", Access.BUTTON)
            w.absent("打开修复包")
            w.shot("02-cancelled")
            require(set(folder.iterdir()) == {source} and identity(source) == original,
                    "Cancellation left output, temporary files or a changed source")
            result.update(cancelled=True, no_candidate=True)
            w.button("调整恢复设置…", Access.BUTTON)
            w.wait_for("修复后保存为", Access.EDIT)
            w.shot("03-retry")
            w.button("开始恢复", Access.BUTTON)
            terminal(w, source, result, "retry_status", "部分完成")
            w.wait_for("已恢复 1 项")
            w.wait_for("原包  已保留")
            w.wait_for("打开修复包", Access.BUTTON)
            w.shot("04-recovered")
            verify(output, digest, size, streamed=False)
            require(set(folder.iterdir()) == {source, output} and identity(source) == original,
                    "Retry left unexpected files or altered the original")
            result.update(retry_in_same_window=True, repaired=identity(output), original_kept=True)
        require(identity(source) == original and identity(output) == result["repaired"] and
                set(folder.iterdir()) == {source, output}, "Close changed the repair results")

    return run


if __name__ == "__main__":
    cases = {"descriptor_8m": case(8), "descriptor_32m": case(32), "descriptor_256m": case(256)}
    if "--cases" not in sys.argv and not any(a.startswith("--cases=") for a in sys.argv):
        sys.argv.extend(["--cases", "descriptor_8m"])
    raise SystemExit(main(cases))
