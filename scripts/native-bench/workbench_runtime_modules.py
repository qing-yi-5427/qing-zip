"""Check GUI dependencies at rest in our isolated x64 Release.

Use the same owned-process check as the passive scroll measurement. No ETW,
visible desktop, shell, clipboard, archive export or global input is needed.
Short-lived helper processes are outside these module inventory samples.
"""
import win32con as wc

from host import digest
from paired_ui import build_binding
from passive_scroll import modules
from workbench import Access, ROOT, TEXT, archive, launch, main, require, same_archive, until
from workbench_focus_windows import FILES, auxiliary


def sample(w, label, result):
    w.shot(label)
    w.app.check(w.hwnd)
    until(lambda: w.app.pids() == [w.app.pid], "Wait for the owned job to settle")
    before = w.app.accounting()
    loaded = modules(w.app, w.hwnd)
    after = w.app.accounting()
    require(w.app.pids() == [w.app.pid] and before["ActiveProcesses"] == after["ActiveProcesses"] == 1
            and before["TotalProcesses"] == after["TotalProcesses"],
            "Expected a stable, single GUI process in the private job")
    system = {name.casefold() for name in loaded["os"]}
    require({"kernel32.dll", "user32.dll"} <= system and not loaded["other_count"],
            "Incomplete module inventory or unexpected non-system DLL")
    require(not any(token in name for name in system for token in ("webview2", "tauri", "webkit")),
            "Unexpected browser runtime in native process")
    result.setdefault("samples", {})[label] = dict(
        loaded=loaded, processes_at_sample=1, job_total_started=after["TotalProcesses"])


def checkpoints(exe, root, out, result):
    require(exe.is_relative_to(ROOT / "dist") and b"QING_ZIP_ISOLATED" in exe.read_bytes(),
            "Use an isolated packaged native release")
    package = build_binding(exe, False)
    result["manifest_sha256"] = package["build_json_sha256"]
    with launch(exe, [], root / "first", out, result) as w:
        w.wait_for("打开压缩包", Access.BUTTON)
        w.wait_for("新建压缩包", Access.BUTTON)
        sample(w, "01-home", result)
    folder = root / "工作区"
    folder.mkdir()
    path = folder / "样本.zip"
    contents = {"说明.txt": TEXT}
    path.write_bytes(archive(contents))
    initial = digest(path)
    with launch(exe, [path], root / "second", out, result) as w:
        w.wait_for("说明.txt", Access.ENTRY)
        sample(w, "02-archive", result)
        w.button("说明.txt", Access.ENTRY)
        w.key(wc.VK_SPACE)
        w.wait_for("复制文本", Access.BUTTON)
        sample(w, "03-preview", result)
        w.key(wc.VK_ESCAPE)
        w.wait_for("说明.txt", Access.ENTRY)
        w.key(wc.VK_F6)
        with auxiliary(w, FILES) as panes:
            panes.wait_for("停止并提示", Access.BUTTON)
            panes.wait_for("左侧，1 项，已选 0 项")
            sample(panes, "04-files", result)
    require(digest(path) == initial and set(folder.iterdir()) == {path}, "Unexpected write")
    same_archive(path, contents)
    require(build_binding(exe, False) == package, "Package changed")
    result.update(source_unchanged=True, package_unchanged=True)


if __name__ == "__main__":
    raise SystemExit(main({"checkpoints": checkpoints}))
