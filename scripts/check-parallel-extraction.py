"""Real overlap, independent cancellation and isolation of ordinary tab extractions."""
import argparse
import json
import os
from pathlib import Path
import runpy
import subprocess
import tempfile
import uuid
import zipfile

import win32api
import win32con
import win32event
import win32process
from playwright.sync_api import expect

helpers = runpy.run_path(str(Path(__file__).with_name("check-quick-extraction.py")))
digest = helpers["digest"]


def create_zip(path, count, *, wrapped=False):
    folder = (path.stem + "/" if wrapped else "") + "docs/"
    with zipfile.ZipFile(path, "w", zipfile.ZIP_DEFLATED) as archive:
        for i in range(count):
            archive.writestr(f"{folder}{i}.txt", f"{path.stem} / {i}\n" * 8)
    return digest(path)


def verify_output(path, count):
    output = path.with_suffix("")
    assert len(list(output.rglob("*.txt"))) == count
    for i in range(count):
        data = (output / "docs" / f"{i}.txt").read_bytes()
        assert data == (f"{path.stem} / {i}\n" * 8).encode()


def forward_open(exe, desktop, root, archive):
    # Same command line as the registered Open verb, on our private desktop.
    startup = win32process.STARTUPINFO()
    startup.lpDesktop = desktop
    env = dict(os.environ, LOCALAPPDATA=str(root / "local"), APPDATA=str(root / "roaming"),
               TEMP=str(root / "transient"), TMP=str(root / "transient"),
               WEBVIEW2_USER_DATA_FOLDER=str(root / "profile"))
    process, thread, *_ = win32process.CreateProcess(
        str(exe), subprocess.list2cmdline([str(exe), str(archive)]), None, None, False,
        win32con.CREATE_UNICODE_ENVIRONMENT, env, str(root), startup)
    try:
        if win32event.WaitForSingleObject(process, 12000) != win32event.WAIT_OBJECT_0:
            win32process.TerminateProcess(process, 1)
            raise AssertionError("the second instance did not forward the archive")
        assert win32process.GetExitCodeProcess(process) == 0
    finally:
        win32api.CloseHandle(thread)
        win32api.CloseHandle(process)


def start(page, paths):
    quick = page.locator("[data-action=quick-extract]")
    tabs = page.locator("[data-archive-tab]")
    expect(tabs).to_have_count(len(paths), timeout=45000)
    for i, path in enumerate(paths):
        expect(tabs.nth(i)).to_have_text(path.name)
    tabs.first.click()
    quick.click()
    expect(quick).to_be_disabled()
    tabs.nth(1).click()
    expect(quick).to_be_enabled()
    quick.click()
    switcher = page.locator("#oa-task-switcher")
    expect(switcher).to_be_visible()
    expect(quick).to_be_disabled()
    return switcher.locator("button")


def overlap(page):
    statuses = page.evaluate("""async () => Promise.all(
        [...document.querySelectorAll('#oa-task-switcher [data-focus-task]')].map(async b=>{
            const id=Number(b.dataset.focusTask);
            const {status,progress}=await window.__TAURI__.core.invoke('operation_status',{id});
            return {id,status,phase:progress.phase};
        }))""")
    assert len({s["id"] for s in statuses}) == 2
    assert all(s["status"] == "running" for s in statuses), statuses
    return statuses


def grouped_compression(exe, root, out):
    """Use the actual receiver and UI, complementary to the native menu probe."""
    a, b = root / "第一个文件夹", root / "文件夹 2"
    a.mkdir()
    b.mkdir()
    paths = [a / "A.txt", b / "B.bin", root / "说明 & 1.txt", root / "无后缀"]
    contents = {path.relative_to(root).as_posix(): b"test" + bytes([i]) for i, path in enumerate(paths)}
    for name, body in contents.items():
        (root / name).write_bytes(body)
    sources = [a, *paths[2:], b]
    archive = root / "混合压缩.zip"
    with helpers["private_process"](exe, root, ["--compress-files", *sources]) as (page, *_):
        expect(page.locator("#qa-format")).to_be_visible(timeout=45000)
        items = page.locator("#qa-inputs").input_value().splitlines()
        assert [Path(item) for item in items] == sources
        page.locator("#qa-format").select_option("zip")
        page.locator("#qa-save").fill(str(archive))
        page.screenshot(path=out / "grouped.png")
        page.locator("[data-action=startcompress]").click()
        expect(page.locator("#qa-overlay")).to_be_hidden(timeout=20000)
        expect(page.locator("#oa-task-panel")).to_contain_text("检查通过", timeout=45000)
        with zipfile.ZipFile(archive) as z:
            members = {name: z.read(name) for name in z.namelist() if not name.endswith("/")}
            assert members == contents
        assert all((root / name).read_bytes() == body for name, body in contents.items())
        page.screenshot(path=out / "created.png")
        helpers["close"](page)
    return {"source_count": len(items), "verified_members": len(members), "zip_sha256": digest(archive)}


def run(exe, root, out):
    a, b, c, d, e = [root / f"{name}.zip" for name in ("春日影集", "会议资料", "新标签", "单独取消", "继续解压")]
    counts = {a: 4400, b: 3900, c: 2, d: 6200, e: 3100}
    original = {p: create_zip(p, n, wrapped=p == a) for p, n in counts.items()}
    desktop = "QzParallelQa" + uuid.uuid4().hex
    errors = []
    result = {"gui_sha256": digest(exe), "private_desktop": True}
    shared = exe.with_name("qing_zip_app.dll")
    if shared.is_file():
        result["app_dll_sha256"] = digest(shared)
    with helpers["private_process"](exe, root, [a, b], desktop_name=desktop) as (page, *_):
        page.on("pageerror", lambda e: errors.append(str(e)))
        tasks = start(page, [a, b])
        result["parallel"] = overlap(page)
        page.screenshot(path=out / "parallel.png")
        forward_open(exe, desktop, root, c)
        expect(page.locator('[data-archive-tab][aria-selected=true]')).to_have_text(c.name, timeout=15000)
        result["after_new_tab"] = overlap(page)
        expect(page.locator("[data-action=quick-extract]")).to_be_disabled()
        for task in (tasks.first, tasks.last):
            expect(task).to_contain_text("已完成", timeout=120000)
        expect(page.locator("[data-action=quick-extract]")).to_be_enabled()
        assert not c.with_suffix("").exists()
        verify_output(a, counts[a])
        verify_output(b, counts[b])
        result["verified_files"] = counts[a] + counts[b]
        helpers["close"](page)
    with helpers["private_process"](exe, root, [d, e]) as (page, *_):
        page.on("pageerror", lambda e: errors.append(str(e)))
        tasks = start(page, [d, e])
        result["before_cancel"] = overlap(page)
        tasks.first.click()
        expect(page.locator("#oa-task-file")).to_have_text(d.name)
        # The first request is not the last started one. Its button must send
        # its own ID, not the global task ID.
        page.locator("#oa-task-cancel").click()
        expect(tasks.first).to_contain_text("已取消", timeout=120000)
        expect(tasks.last).to_contain_text("已完成", timeout=120000)
        page.locator("[data-view=history]").click()
        cards = page.locator("#oa-history-list [data-job-card]")
        expect(cards.filter(has_text=d.name)).to_contain_text("已取消")
        expect(cards.filter(has_text=e.name)).to_contain_text(f"已解压 {counts[e]} 个文件")
        page.screenshot(path=out / "cancel-one.png")
        assert not list(d.with_suffix("").rglob("*.txt"))
        verify_output(e, counts[e])
        result["cancelled_output_files"] = 0
        result["other_verified_files"] = counts[e]
        helpers["close"](page)
    with helpers["private_process"](exe, root, [d, c]) as (page, *_):
        page.on("pageerror", lambda e: errors.append(str(e)))
        tabs = page.locator("[data-archive-tab]")
        expect(tabs).to_have_count(2, timeout=45000)
        tabs.first.click()
        page.locator("[data-action=quick-extract]").click()
        tabs.last.click()
        page.keyboard.press("Control+e")
        destination = page.locator("#qa-destination")
        busy_output = d.with_suffix("")
        destination.fill(str(busy_output))
        start_button = page.locator("[data-action=startextract]")
        start_button.click()
        expect(page.locator("#qa-formerror")).to_contain_text("与运行中的任务重叠")
        page.screenshot(path=out / "overlap-blocked.png")
        destination.fill(str(root))
        start_button.click()
        expect(page.locator("#qa-overlay")).to_be_hidden()
        for task in page.locator("#oa-task-switcher button").all():
            expect(task).to_contain_text("已完成", timeout=120000)
        verify_output(d, counts[d])
        verify_output(c, counts[c])
        assert not (busy_output / c.stem).exists()
        result["overlap_blocked_and_retargeted"] = True
        helpers["close"](page)
    assert not errors, errors
    assert all(digest(p) == old for p, old in original.items())
    result["all_sources_unchanged"] = True
    result["grouped_compression"] = grouped_compression(exe, root, out)
    return result


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--exe", type=Path, required=True)
    parser.add_argument("--out", type=Path, required=True)
    args = parser.parse_args()
    args.out.mkdir(parents=True, exist_ok=False)
    with helpers["temporary"](Path(tempfile.gettempdir())) as fixture:
        receipt = run(args.exe.resolve(strict=True), fixture, args.out.resolve())
    receipt["fixture_removed"] = not fixture.exists()
    (args.out / "receipt.json").write_text(json.dumps(receipt, indent=2) + "\n", encoding="utf-8")
    print(json.dumps(receipt))
