"""Run ordinary recovery flows on an isolated Win32 desktop and WebView2 profile.

Uses Playwright + pywin32 from check-nested-multi-layer.py. Does not register
anything with Explorer or invoke a shell recycle operation.
"""
import argparse
from contextlib import contextmanager
import hashlib
import json
from pathlib import Path
import runpy
import shutil
import subprocess
import tempfile
import time
import warnings
import zipfile

from playwright.sync_api import Error, expect
import win32event
import win32process

desktop = runpy.run_path(str(Path(__file__).with_name("check-nested-multi-layer.py")))
fixtures = runpy.run_path(str(Path(__file__).with_name("check-zip-recovery.py")))


def digest(path):
    return hashlib.sha256(path.read_bytes()).hexdigest()


def eventually(check, seconds=15):
    deadline = time.monotonic() + seconds
    while time.monotonic() < deadline:
        if check():
            return
        time.sleep(.05)
    assert check(), "output did not arrive"


class Window:
    def __init__(self, page, out):
        self.page = page
        self.loc = page.locator
        self.output = out
        self.errors = []
        page.on("pageerror", lambda error: self.errors.append(str(error)))
        self.session = page.context.new_cdp_session(page)
        self.size(780, 620)
        self.overlay = self.loc("#qa-overlay")

    def size(self, width, height, scale=1):
        self.session.send("Emulation.setDeviceMetricsOverride",
                          dict(width=width, height=height, deviceScaleFactor=scale, mobile=False))
        self.page.wait_for_timeout(150)

    def button(self, action):
        return self.loc(f'[data-action="{action}"]:visible').first

    def click(self, action):
        self.button(action).click()

    def capture(self, name):
        self.page.wait_for_timeout(220)
        self.page.screenshot(path=self.output / (name + ".png"))

    def close_dialog(self):
        self.page.keyboard.press("Escape")
        expect(self.overlay).to_be_hidden()

    def fully_visible(self, control):
        expect(control).to_be_visible()
        bounds = control.evaluate("""el => {
          const r = el.getBoundingClientRect();
          const middle = document.elementFromPoint((r.left+r.right)/2,(r.top+r.bottom)/2);
          return [r.left>=0&&r.top>=0&&r.right<=innerWidth+1&&r.bottom<=innerHeight+1,
                  el.contains(middle), r.toJSON()];
        }""")
        assert bounds[:2] == [True, True], bounds


@contextmanager
def launch(args, root, archive):
    root.mkdir(exist_ok=True)
    with desktop["private_process"](args.exe, root, archive) as (page, process, _):
        ui = Window(page, args.out)
        try:
            yield ui
            assert not ui.errors, ui.errors
            try:
                ui.loc('[data-window="close"]').click()
            except Error:
                pass
            assert win32event.WaitForSingleObject(process, 10000) == win32event.WAIT_OBJECT_0
            assert win32process.GetExitCodeProcess(process) == 0
        except BaseException:
            try:
                ui.capture("failure")
                print(page.locator("body").inner_text()[-800:])
                print(ui.errors)
            except Error:
                pass
            raise
    # WebView2 may finish flushing the isolated profile after the host exits.
    time.sleep(.48)


def check_rar(args, t, passed):
    reference = next(args.fixtures.rglob("multivol_rev.part1.rar"))
    folder = t / "原卷"
    folder.mkdir()
    expected = {}
    for source in reference.parent.glob("multivol_rev.*"):
        if source.suffix == ".rar":
            expected[source.name] = digest(source)
        if source.name not in ("multivol_rev.part2.rar", "multivol_rev.part3.rar"):
            shutil.copyfile(source, folder / source.name)
    originals = {f.name: digest(f) for f in folder.iterdir()}
    with launch(args, t / "rar", folder / reference.name) as ui:
        expect(ui.overlay).to_contain_text("multivol_rev.part2.rar")
        expect(ui.overlay).to_contain_text("multivol_rev.part3.rar")
        ui.fully_visible(ui.button("recovery-volumes"))
        expect(ui.button("open-submit")).to_have_text("重新检查")
        ui.capture("01-missing")
        ui.click("recovery-rar-failed")
        new = Path(ui.loc("#oa-rar-dest").input_value())
        assert new.parent == folder and not new.exists()
        ui.click("recovery-run-rar")
        expect(ui.overlay).to_contain_text("已通过整包校验")
        assert {p.name: digest(p) for p in new.iterdir()} == expected
        assert {p.name: digest(p) for p in folder.iterdir() if p.is_file()} == originals
        passed.append("two-missing-rebuilt-and-compared")
        ui.capture("02-restored")
        ui.click("recovery-open-rar")
        expect(ui.loc("#qa-rows")).to_contain_text("random_16k.bin")
        ui.click("app-menu")
        ui.loc("#oa-menu [data-menu=file]").click()
        ui.click("recovery-repack")
        target = Path(ui.loc("#oa-repack-dest").input_value())
        ui.capture("03-repack")
        ui.click("recovery-run-repack")
        expect(ui.loc("#qa-inputs")).to_have_value(str(target))
        assert (target / "random_16k.bin").stat().st_size == 16384
        ui.loc("#qa-save").fill("result.zip")
        ui.loc("#oa-save-folder").fill(str(t))
        ui.click("startcompress")
        eventually(lambda: (t / "result.zip").is_file())
        expect(ui.loc("#oa-task-panel")).to_contain_text("已完成")
        with zipfile.ZipFile(t / "result.zip") as z:
            members = [e for e in z.infolist() if not e.is_dir()]
            assert len(members) == 1 and members[0].filename.endswith("random_16k.bin")
            assert z.read(members[0]) == (target / "random_16k.bin").read_bytes()
        for name in expected:
            assert digest(new / name) == expected[name]
        passed.append("read-only-repack-confirmed-and-read-back")


def check_volumes(args, t, passed):
    ordinary = t / "data.txt"
    ordinary.write_bytes(bytes(range(251)) * 800)
    seven = args.exe.parent / "runtime/7zip/7z.exe"
    subprocess.run([seven, "a", "-mx0", "-v64k", "sample.7z", ordinary.name],
                   cwd=t, capture_output=True, check=True, timeout=45)
    volumes = {part: digest(part) for part in t.glob("sample.7z.*")}
    assert len(volumes) == 4
    with launch(args, t / "later-part", t / "sample.7z.002") as ui:
        expect(ui.button("open-submit")).to_have_text("打开第一卷")
        expect(ui.overlay).to_contain_text("sample.7z.001")
        ui.capture("19-first-volume")
        ui.click("open-submit")
        expect(ui.loc("#qa-rows")).to_contain_text(ordinary.name)
        expect(ui.loc("[data-archive-tab]")).to_contain_text("sample.7z.001")
        assert volumes == {part: digest(part) for part in t.glob("sample.7z.*")}
        passed.append("switch-to-first-volume-without-modifying-inputs")
    source = t / "原卷"
    first = source / "multivol_rev.part1.rar"
    rev = source / "multivol_rev.part1.rev"
    lost = ["multivol_rev.part2.rar", "multivol_rev.part3.rar"]
    with launch(args, t / "batch-failed-volumes", None) as ui:
        ui.loc("[data-view=tools]").click()
        ui.click("batch")
        ui.loc("#qa-batch-inputs").fill(str(first))
        ui.loc("#qa-batch-op").select_option("extract")
        ui.loc("#qa-batch-dest").fill(str(t))
        ui.click("batch-start")
        result = ui.loc("#oa-batch-result")
        for name in lost:
            expect(result).to_contain_text(name)
        expect(result).to_contain_text("分卷不完整")
        if ui.overlay.is_visible():
            ui.close_dialog()
        result.locator("summary").click()
        ui.capture("18-batch-volumes")
        passed.append("batch-lists-missing-parts")
    with launch(args, t / "recheck", first) as ui:
        expect(ui.overlay).to_contain_text(lost[0])
        for name in lost:
            shutil.copyfile(next(args.fixtures.rglob(name)), source / name)
        ui.click("open-submit")
        expect(ui.loc("#qa-rows")).to_contain_text("random_16k.bin")
        passed.append("supply-missing-parts-and-recheck")
    archive = t / "partial-family.zip"
    with zipfile.ZipFile(archive, "w") as wrapper:
        for item in source.glob("*.rar"):
            if item.name not in lost:
                wrapper.write(item, item.name)
    with launch(args, t / "nested-volume", archive) as ui:
        ui.click("extract-menu")
        ui.click("extract-deep")
        ui.click("startextract")
        expect(ui.loc("#oa-task-panel")).to_contain_text("待继续")
        ui.loc("[data-view=history]").click()
        ui.click("recovery-list")
        ui.click("recovery-resume-0")
        problem = ui.loc("#oa-deep-node-reason")
        for name in lost:
            expect(problem).to_contain_text(name)
        expect(problem).to_contain_text("分卷不完整")
        ui.capture("17-deep-missing")
        ui.close_dialog()
        passed.append("deep-lists-missing-parts")
    with launch(args, t / "open-rev", rev) as ui:
        expect(ui.loc("#oa-rar-path")).to_have_value(str(rev))
        field = ui.loc("#oa-rar-dest")
        expect(field).not_to_have_attribute("aria-busy", "true")
        assert not Path(field.input_value()).exists()
        ui.close_dialog()
        passed.append("rev-opens-recovery-without-writing")
    single = Path(__file__).resolve().parents[1] / "qzip-rs/tests/fixtures/deep/rar5-m3.rar"
    assert single.is_file(), single
    for suffix in ("", ".zip"):
        renamed = t / ("renamed" + suffix)
        shutil.copyfile(single, renamed)
        with launch(args, t / ("renamed-profile" + suffix), renamed) as ui:
            ui.loc("#qa-rows [data-select]").first.click()
            ui.page.keyboard.press("F2")
            expect(ui.overlay).to_be_hidden()
            ui.click("app-menu")
            ui.loc("#oa-menu [data-menu=file]").click()
            expect(ui.button("recovery-repack")).to_be_visible()
            ui.page.keyboard.press("Escape")
            ui.page.keyboard.press("Escape")
        assert digest(single) == digest(renamed)
    passed.append("rar-without-extension-and-disguised-as-zip")


def check_collisions(args, t, passed):
    archive = t / "冲突.zip"
    with warnings.catch_warnings(), zipfile.ZipFile(archive, "w", zipfile.ZIP_DEFLATED) as z:
        warnings.simplefilter("ignore", UserWarning)
        for i, name in enumerate(("same.txt", "same.txt", "SAME.TXT", "safe.txt")):
            z.writestr(name, f"text {i}")
    before = digest(archive)
    with launch(args, t / "collision", archive) as ui:
        expect(ui.button("recovery-conflicts")).to_have_text("同名文件 · 3")
        ui.loc('[data-select="same (2).txt"]').click()
        ui.loc("#qa-search").fill("same")
        expect(ui.loc("#qa-rows [data-select]")).to_have_count(3)
        expect(ui.loc("th[data-column]:visible")).to_have_count(2)
        assert ui.loc("th[data-column]:visible").all_text_contents() == ["名称", "大小"]
        expect(ui.loc("#oa-columns-scroll")).to_be_hidden()
        ui.capture("04-narrow")
        ui.click("columns")
        ui.click("columns-all")
        ui.click("columns-apply")
        expect(ui.loc("#oa-columns-scroll")).to_be_visible()
        expect(ui.loc('[data-select="same (2).txt"]')).to_be_checked()
        ui.click("columns-scroll")
        assert ui.loc("#oa-archive-scroll").evaluate("el => el.scrollLeft") > 1
        ui.click("columns")
        ui.click("columns-reset")
        ui.click("columns-apply")
        expect(ui.loc("#oa-columns-scroll")).to_be_hidden()
        expect(ui.loc('[data-select="same (2).txt"]')).to_be_checked()
        passed.append("narrow-and-expanded-columns-preserve-selection")
        ui.loc('button[data-entry="same (2).txt"]').dblclick()
        expect(ui.overlay).to_contain_text("text 1")
        ui.close_dialog()
        ui.click("recovery-conflicts")
        expect(ui.overlay).to_contain_text("same (2).txt")
        ui.capture("05-ordinal")
        ui.click("recovery-extract-all")
        expect(ui.loc("#qa-conflict")).to_have_value("rename")
        expect(ui.loc("#qa-conflict")).to_be_disabled()
        expect(ui.loc("#oa-recycle-after")).to_be_disabled()
        ui.click("startextract")
        expect(ui.loc("#oa-task-panel")).to_contain_text("已完成")
        expected = {"same (1).txt": b"text 0", "same (2).txt": b"text 1",
                    "SAME (3).TXT": b"text 2", "safe.txt": b"text 3"}
        assert fixtures["outputs"](archive.with_suffix("")) == expected
        assert digest(archive) == before
        passed.append("second-duplicate-preview-and-keep-all")


def check_salvage(args, t, passed):
    archive = t / "crc.zip"
    with zipfile.ZipFile(archive, "w") as z:
        z.writestr("safe.txt", b"untouched")
        z.writestr("other.txt", b"broken other")
    before = archive.read_bytes().replace(b"broken other", b"broken OTHER")
    archive.write_bytes(before)
    with launch(args, t / "crc-profile", archive) as ui:
        ui.loc('[data-select="safe.txt"]').click()
        ui.click("quick-extract")
        retry = ui.loc('#oa-task-panel [data-action^="extract-retry-"]').first
        expect(retry).to_have_text("取回选中文件…")
        assert not archive.with_suffix("").exists()
        ui.capture("06-zip-error")
        retry.click()
        ui.fully_visible(ui.button("recovery-run-salvage"))
        dest = Path(ui.loc("#oa-salvage").input_value())
        assert not dest.exists()
        ui.capture("07-selection")
        ui.click("recovery-run-salvage")
        expect(ui.overlay).to_contain_text("已取回并校验 1 个文件")
        expect(ui.overlay).to_contain_text("整包未通过校验")
        assert fixtures["outputs"](dest) == {"safe.txt": b"untouched"}
        assert archive.read_bytes() == before
        ui.capture("08-partial")
        ui.close_dialog()
        passed.append("crc-outside-explicit-selection-only")


def check_mixed(args, t, passed):
    archive = t / "mixed-page.zip"
    with warnings.catch_warnings(), zipfile.ZipFile(archive, "w") as z:
        warnings.simplefilter("ignore", UserWarning)
        for value in (b"first chosen", b"second chosen"):
            z.writestr(fixtures["Legacy"]("付款.txt", "gbk"), value)
        z.writestr("第三项.txt", b"bad-checksum")
    before = archive.read_bytes().replace(b"bad-checksum", b"BAD-checksum")
    archive.write_bytes(before)
    with launch(args, t / "mixed-profile", archive) as ui:
        ui.click("codepage")
        ui.loc("#oa-codepage").select_option("936")
        expect(ui.loc("#oa-codepage-names")).to_contain_text("付款 (2).txt")
        ui.click("codepage-apply")
        name = "付款 (2).txt"
        row = ui.loc(f'button[data-entry="{name}"]')
        row.dblclick()
        expect(ui.overlay).to_contain_text("second chosen")
        ui.close_dialog()
        ui.loc(f'[data-select="{name}"]').check()
        ui.click("quick-extract")
        expect(ui.loc("#qa-conflict")).to_have_value("rename")
        ui.click("startextract")
        retry = ui.loc('#oa-task-panel [data-action^="extract-retry-"]').first
        expect(retry).to_have_text("取回选中文件…")
        assert not archive.with_suffix("").exists()
        retry.click()
        dest = Path(ui.loc("#oa-salvage").input_value())
        ui.click("recovery-run-salvage")
        expect(ui.overlay).to_contain_text("已取回并校验 1 个文件")
        assert fixtures["outputs"](dest) == {name: b"second chosen"}
        assert archive.read_bytes() == before
        ui.close_dialog()
        passed.append("manual-page-ordinal-preview-and-verified-recovery")


def check_deep(args, t, passed):
    archive = t / "nested.zip"
    with zipfile.ZipFile(archive, "w") as z:
        z.writestr("safe.txt", b"checked")
        z.writestr("broken.zip", b"PK\x03\x04cut off")
    profile = t / "sessions"
    with launch(args, profile, archive) as ui:
        ui.click("extract-menu")
        ui.click("extract-deep")
        ui.click("startextract")
        expect(ui.loc("#oa-task-panel")).to_contain_text("待继续")
        ui.loc("[data-view=history]").click()
        ui.click("recovery-list")
        expect(ui.loc("#oa-recovery-list")).to_contain_text("可继续")
        expect(ui.loc("#oa-recovery-list input")).to_have_count(0)
        ui.capture("09-live")
        ui.click("recovery-resume-0")
        expect(ui.loc("#oa-deep-session")).to_have_count(1)
        ui.close_dialog()
        passed.append("live-session-managed-not-recyclable")
    recovery = next((profile / "local/qing-zip/DeepRecovery").glob("deep-*"))
    receipt = next((profile / "local/qing-zip/DeepRecoveryIndex").glob("*.json"))
    assert "safe.txt" not in receipt.read_text(encoding="utf-8")
    assert next(recovery.rglob("safe.txt")).read_bytes() == b"checked"
    with launch(args, profile, None) as ui:
        ui.loc("[data-view=history]").click()
        ui.click("recovery-list")
        expect(ui.loc("#oa-recovery-list")).to_contain_text("仅可取回文件")
        ui.loc("#oa-recovery-list input").check()
        ui.click("recovery-review")
        expect(ui.button("recovery-confirm")).to_be_visible()
        ui.capture("10-confirm")
        ui.click("recovery-back")
        expect(ui.loc("#oa-recovery-list input")).to_be_checked()
        # This extra ordinary file must disable recycling after refresh.
        extra = next(recovery.glob("node-*")) / "added.txt"
        extra.write_bytes(b"keep")
        ui.overlay.locator('[data-action="recovery-list"]').click()
        expect(ui.loc("#oa-recovery-list")).to_contain_text("仅可取回文件")
        expect(ui.loc("#oa-recovery-list input")).to_have_count(0)
        assert extra.read_bytes() == b"keep"
        ui.capture("11-changed")
        ui.close_dialog()
        passed.append("restart-review-cancel-and-change-lockout")


def check_encoding_and_pages(args, t, passed):
    src = t / "cp.zip"
    with zipfile.ZipFile(src, "w") as z:
        z.writestr(fixtures["Legacy"]("付款.txt", "gbk"), b"content")
    with launch(args, t / "settings", src) as ui:
        ui.click("codepage")
        expect(ui.loc('option[value="866"]')).to_have_count(1)
        choices = ui.loc(".oa-codepage-choices button")
        assert 2 <= choices.count() <= 3
        ui.capture("12-candidates")
        ui.loc('[data-candidate="936"]').click()
        expect(ui.loc("#oa-codepage-names")).to_contain_text("付款.txt")
        ui.click("codepage-apply")
        expect(ui.loc("#qa-rows")).to_contain_text("付款.txt")
        passed.append("codepage-picker-and-preview")
        ui.loc("[data-view=settings]").click()
        ui.click("jump-shell")
        ui.fully_visible(ui.button("associations"))
        ui.fully_visible(ui.button("shell-open-entry"))
        expect(ui.loc("#oa-shell-settings-title")).to_be_focused()
        ui.capture("13-settings")
        ui.size(780, 620, 2)
        ui.page.emulate_media(forced_colors="active")
        ui.click("jump-privacy")
        ui.fully_visible(ui.button("password-book"))
        ui.capture("14-high-contrast")
        ui.page.emulate_media(forced_colors="none")
        ui.size(780, 620)
        ui.loc("[data-view=tools]").click()
        ui.click("batch")
        other = t / "auto.zip"
        with zipfile.ZipFile(other, "w") as z:
            z.writestr(fixtures["Legacy"]("領取資料.txt", "big5"), b"content")
            z.writestr(fixtures["Legacy"]("繁體中文.txt", "big5"), b"other")
        paths = [other, t / "crc.zip"]
        ui.loc("#qa-batch-inputs").fill("\n".join(map(str, paths)))
        ui.loc("#qa-batch-op").select_option("extract")
        ui.loc("#qa-batch-dest").fill(str(t))
        ui.fully_visible(ui.button("batch-start"))
        ui.click("batch-start")
        expect(ui.loc("#oa-batch-result")).to_contain_text("失败 1")
        if ui.overlay.is_visible():
            ui.close_dialog()
        ui.fully_visible(ui.button("batch-new"))
        ui.fully_visible(ui.button("batch-retry-failed"))
        assert (t / "1-auto/領取資料.txt").read_bytes() == b"content"
        ui.capture("15-batch")
        ui.click("batch-new")
        expect(ui.loc("#qa-batch-inputs")).to_have_value("")
        expect(ui.loc("#qa-batch-dest")).to_have_value(str(t))
        ui.fully_visible(ui.button("batch-start"))
        ui.capture("16-new-batch")
        passed.append("settings-and-batch-small-window")


def main():
    p = argparse.ArgumentParser()
    p.add_argument("--exe", type=Path, required=True)
    p.add_argument("--fixtures", type=Path, required=True)
    p.add_argument("--out", type=Path, required=True)
    args = p.parse_args()
    args.exe = args.exe.resolve()
    args.out.mkdir(exist_ok=True, parents=True)
    passed = []
    with tempfile.TemporaryDirectory(prefix="qz-recovery-ui-") as folder:
        try:
            for check in (check_rar, check_volumes, check_collisions, check_salvage, check_mixed, check_deep, check_encoding_and_pages):
                print(check.__name__, flush=True)
                check(args, Path(folder), passed)
        finally:
            time.sleep(.9)
    result = dict(exe_sha256=digest(args.exe), passed=passed,
                  simulated=["780x620", "device scale factor 2", "forced-colors"],
                  recycle="confirmation cancelled")
    (args.out / "report.json").write_text(json.dumps(result, ensure_ascii=False, indent=2) + "\n", encoding="utf-8")
    print(len(passed), "passed")


if __name__ == "__main__":
    main()
