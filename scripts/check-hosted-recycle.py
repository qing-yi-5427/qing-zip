"""Verify extraction and restoration of script-owned ZIP fixtures on a fresh hosted Windows runner."""
import argparse
import ctypes
from ctypes import wintypes
import json
import os
from pathlib import Path
import runpy
import subprocess
import tempfile
import time
from uuid import uuid4
from zipfile import ZIP_DEFLATED, ZipFile


CONTENTS = {"one.txt": b"first published file\n", "two.txt": b"second published file\n"}
EXISTING = b"pre-existing destination data\n"
RECYCLED_MESSAGE = "原压缩包已移入回收站"
# FMTID_Displaced / PID_DISPLACED_FROM in the Windows SDK, shlguid.h.
ORIGINAL_FOLDER = "{9B174B33-40FF-11D2-A27E-00C04FC38A71} 2"


def until(probe, description):
    deadline = time.monotonic() + 16
    while time.monotonic() < deadline:
        value = probe()
        if value:
            return value
        time.sleep(0.12)
    raise AssertionError(f"Did not observe {description}")


def recycled_item(shell, archive, observations=None):
    from pywintypes import com_error

    folder = shell.NameSpace(10)  # ssfBITBUCKET
    if folder is None:
        raise RuntimeError("The Windows Recycle Bin namespace is unavailable")
    matches = []
    for item in folder.Items():
        if str(item.Name).casefold() not in (archive.name.casefold(), archive.stem.casefold()):
            continue
        values = {}
        try:
            values["sdk_property"] = item.ExtendedProperty(ORIGINAL_FOLDER)
        except com_error as error:
            values["sdk_property_hresult"] = f"0x{error.hresult & 0xffffffff:08X}"
        try:
            # The hosted Windows Recycle Bin displays Original Location in column 1.
            values["original_location_column"] = folder.GetDetailsOf(item, 1)
        except com_error as error:
            values["original_location_hresult"] = f"0x{error.hresult & 0xffffffff:08X}"
        found = any(isinstance(value, str) and value and Path(value) == archive.parent for value in values.values())
        if observations is not None:
            facts = {"unique_name_matches": True, "origin_matches": found,
                     "properties": {key: {"type": type(value).__name__, "value": str(value)} for key, value in values.items()}}
            if facts not in observations:
                observations.append(facts)
        if found:
            matches.append(item)
    if len(matches) > 1:
        raise AssertionError("Several Recycle Bin entries matched the unique fixture")
    return matches[0] if matches else None


def restore_fixture(shell, archive, observations=None):
    item = until(lambda: recycled_item(shell, archive, observations), "the fixture in the Windows Recycle Bin")
    verbs = [verb for verb in item.Verbs() if verb.Name.replace("&", "").strip().casefold() in ("restore", "还原")]
    if len(verbs) != 1 or archive.exists():
        raise AssertionError("Could not unambiguously restore the single absent fixture")
    verbs[0].DoIt()
    until(lambda: archive.is_file() and recycled_item(shell, archive) is None,
          "the recovered archive at its original location")


def volume_recycle_counts(path):
    class Query(ctypes.Structure):
        _fields_ = [("size", wintypes.DWORD), ("bytes", ctypes.c_int64), ("count", ctypes.c_int64)]

    api = ctypes.WinDLL("shell32").SHQueryRecycleBinW
    api.argtypes = [wintypes.LPCWSTR, ctypes.POINTER(Query)]
    info = Query(ctypes.sizeof(Query))
    hr = api(path.anchor, ctypes.byref(info))
    return {"volume": path.drive, "hresult": f"0x{hr & 0xffffffff:08X}", "items": info.count, "bytes": info.bytes}


def shell_control(shell, archive, sha, snapshot):
    from win32com.shell import shell as api, shellcon

    control = archive.with_name("qing-shell-control-" + uuid4().hex + ".zip")
    with control.open("xb") as file:
        file.write(archive.read_bytes())
    original = sha(control)
    snapshot["before"] = volume_recycle_counts(control)
    flags = shellcon.FOF_ALLOWUNDO | shellcon.FOF_SILENT | shellcon.FOF_NOERRORUI | shellcon.FOF_NOCONFIRMATION
    result, aborted = api.SHFileOperation((0, shellcon.FO_DELETE, str(control), None, flags, None, None))
    snapshot.update(exit=result, aborted=bool(aborted), source_exists=control.is_file(),
                    after=volume_recycle_counts(control), matches=[])
    if not control.is_file():
        try:
            restore_fixture(shell, control, snapshot["matches"])
        except AssertionError as error:
            snapshot["restore_error"] = str(error)
        else:
            snapshot["restored_sha256"] = sha(control)
            snapshot["restored_hash_matches"] = snapshot["restored_sha256"] == original
    snapshot["source_before_sha256"] = original


def choose_skip(browser):
    browser.click("#qa-conflict")
    browser.key("Home", "Home", 36)
    browser.key("ArrowDown", "ArrowDown", 40)
    browser.key("ArrowDown", "ArrowDown", 40)
    browser.key("Enter", "Enter", 13)
    browser.wait('document.querySelector("#qa-conflict").value === "skip"')


def exercise(name, executable, case, output, shell, debug, gui, report, with_control):
    archive = case / f"qing-recycle-{name}-{uuid4().hex}.zip"
    with ZipFile(archive, "x", ZIP_DEFLATED) as fixture:
        if name == "full":
            fixture.writestr("./", b"")
        for file, contents in CONTENTS.items():
            fixture.writestr(file, contents)
    sha = gui["sha"]
    original = sha(archive)
    target = case / "output"
    target.mkdir()
    if name in ("skip", "conflict"):
        (target / "one.txt").write_bytes(EXISTING)
    browser = gui["Browser"]()
    snapshot = {"source_before_sha256": original}
    report["cases"][name] = snapshot
    if with_control and name == "full":
        snapshot["ordinary_shell_same_parent_control"] = {}
        shell_control(shell, archive, sha, snapshot["ordinary_shell_same_parent_control"])
        snapshot["bin_before"] = volume_recycle_counts(archive)
    try:
        browser.start(executable, case / "profile", archive, debug=debug)
        identity = browser.command("Runtime.evaluate", expression="window.__TAURI__.core.invoke('current_executable')",
                                   returnByValue=True, awaitPromise=True)
        if Path(identity["result"]["value"]).resolve() != executable:
            raise AssertionError("The WebView does not belong to the staged product")
        active = browser.wait('document.querySelector(\'[data-archive-tab][aria-selected="true"]\')?.title')
        if Path(active).resolve(strict=True) != archive.resolve(strict=True):
            raise AssertionError("The selected tab is not the ZIP created for this case")
        if name in ("manual", "manual-changed"):
            browser.wait('document.querySelector(\'[data-select="one.txt"]\')?.getClientRects().length')
            browser.key("Delete", "Delete", 46, modifiers=2)
            browser.wait("!!document.querySelector('#oa-recycle-selection')")
            browser.screenshot(output / f"{name}-confirm.png")
            if name == "manual-changed":
                replacement = case / "other.zip"
                with ZipFile(replacement, "x", ZIP_DEFLATED) as fixture:
                    fixture.writestr("unseen.txt", b"keep these new bytes")
                replacement.replace(archive)
                snapshot["replacement_sha256"] = sha(archive)
            browser.click('[data-action="recycle-confirm"]')
            if name == "manual-changed":
                browser.wait("document.body.innerText.includes('请刷新') || document.body.innerText.includes('已变化')")
                browser.screenshot(output / f"{name}-rejected.png")
                assert archive.is_file() and recycled_item(shell, archive) is None
                assert sha(archive) == snapshot["replacement_sha256"]
                snapshot["replacement_preserved"] = True
            else:
                until(lambda: not archive.exists(), "the reviewed ZIP to leave its directory")
                snapshot["recycle_matches"] = []
                restore_fixture(shell, archive, snapshot["recycle_matches"])
                assert sha(archive) == original
                snapshot["restored_from_recycle_bin"] = True
            snapshot["source_final_sha256"] = sha(archive)
            return
        if name == "selected":
            browser.click('[data-select="one.txt"]')
        browser.click('[data-action="extract-menu"]')
        browser.click('[data-action="extract-recycle"]')
        browser.fill("#qa-destination", target)
        if browser.evaluate('document.querySelector("#qa-smart").checked'):
            browser.click("#qa-smart")
        browser.wait('document.querySelector("#oa-recycle-after").value === "recycle"')
        if name == "selected":
            browser.click('input[name="extract-scope"][value="selected"]')
        if name == "skip":
            choose_skip(browser)
        blocked = name in ("selected", "skip")
        snapshot["recycle_option_blocked"] = browser.evaluate('''(() => {
            const input = document.querySelector("#oa-recycle-after");
            return input.disabled && input.value === "keep";
        })()''')
        if blocked != snapshot["recycle_option_blocked"]:
            raise AssertionError("Unexpected recycle eligibility for the chosen extraction options")
        browser.screenshot(output / f"{name}-options.png")
        browser.click('[data-action="startextract"]')
        terminal = "failed" if name == "conflict" else "complete"
        browser.wait('document.querySelector("#qa-overlay").hidden')
        job = browser.wait('Number(document.querySelector("#oa-task-output").dataset.jobOutput)')
        card = f'[data-job-card="{job}"]'
        status = f'{card} .qa-badge[data-state="{terminal}"]'
        browser.click('[data-view="history"]')
        browser.wait(f'document.querySelector({json.dumps(status)})?.getClientRects().length')
        result_selector = json.dumps(card + " .qa-jobresult")
        result_text = f'document.querySelector({result_selector})?.textContent'
        if name == "full":
            browser.wait(f'{result_text}.includes({json.dumps(RECYCLED_MESSAGE)}) || '
                         f'{result_text}.includes("但原压缩包未移入回收站")')
        else:
            browser.wait(result_text)
        result = browser.evaluate(f'document.querySelector({result_selector}).textContent')
        snapshot["result"] = result.replace(str(case), "<fixture>")
        snapshot["terminal"] = terminal
        snapshot["source_present_after_extraction"] = archive.is_file()
        browser.screenshot(output / f"{name}-result.png")
        expected = {
            "selected": {"one.txt": CONTENTS["one.txt"]},
            "skip": {"one.txt": EXISTING, "two.txt": CONTENTS["two.txt"]},
            "conflict": {"one.txt": EXISTING},
            "full": CONTENTS,
        }[name]
        actual = {file.name: file.read_bytes() for file in target.iterdir()}
        if actual != expected:
            raise AssertionError(f"{name}: output files did not match the expected contents")
        if name == "full":
            snapshot["bin_after"] = volume_recycle_counts(archive)
            snapshot["recycle_matches"] = []
            if archive.exists() or RECYCLED_MESSAGE not in result:
                raise AssertionError("Complete extraction did not report a Recycle Bin move")
            restore_fixture(shell, archive, snapshot["recycle_matches"])
            snapshot["restored_from_recycle_bin"] = True
            if with_control and not snapshot["ordinary_shell_same_parent_control"].get("restored_hash_matches"):
                raise AssertionError("The independent same-parent Shell control did not restore the test bytes")
        elif not archive.is_file() or RECYCLED_MESSAGE in result or recycled_item(shell, archive) is not None:
            raise AssertionError(f"{name}: an ineligible source was recycled or reported as recycled")
        snapshot["source_final_sha256"] = sha(archive)
        if snapshot["source_final_sha256"] != original:
            raise AssertionError(f"{name}: the archive bytes changed")
        snapshot["output_sha256"] = {file: sha(target / file) for file in actual}
    finally:
        browser.close()


def quick_fixture(executable, env, archive, payload):
    def call(*args, password):
        subprocess.run([executable.with_name("obz.exe"), *args, "--password-stdin"], check=True,
                       input=(password + "\n").encode(), capture_output=True, env=env,
                       timeout=45, creationflags=subprocess.CREATE_NO_WINDOW)

    folder = archive.parent / "photos"
    folder.mkdir()
    (folder / "end.txt").write_bytes(payload)
    inner = archive.parent / "inside.zip"
    first, second = "hosted outer", "hosted inner"
    for source, target, secret in ((folder, inner, second), (inner, archive, first)):
        call("create", target, source, "--format", "zip", "--encryption", "AES256", password=secret)
    for index, secret in enumerate((second, first, "unmatched")):
        call("vault-put", f"test{index}", "--label", f"fixture {index}", password=secret)


def exercise_quick(executable, case, output, shell, debug, gui, report):
    """Invoke only our own verified verb on a unique nested ZIP on the disposable runner."""
    import winreg

    verb_key = r"Software\Classes\*\shell\qing-zip-quick-extract"
    settings = r"Software\OpenArchive\Extraction"
    user = winreg.HKEY_CURRENT_USER

    def read(key, name=""):
        try:
            with winreg.OpenKey(user, key) as handle:
                return winreg.QueryValueEx(handle, name)[0]
        except FileNotFoundError:
            return None

    if read(verb_key, "QingZipExecutable") is not None or read(settings, "KeepInitialArchive") is not None:
        raise RuntimeError("Expected a clean runner for the one-click defaults")
    browser = gui["Browser"]()
    snapshot = report["cases"]["quick"] = {}
    sha = gui["sha"]
    archive = case / f"qing-quick-{uuid4().hex}.zip"
    payload = b"only final content should remain\n"

    def invoke(keep):
        label = "保留原包" if keep else "成功后回收原包"
        switch = "--quick-extract-keep" if keep else "--quick-extract"
        command = read(verb_key + r"\command")
        if command != f'"{executable}" {switch} "%1"':
            raise AssertionError("Unexpected target for the installed Shell verb")

        def find():
            item = shell.NameSpace(str(case)).ParseName(archive.name)
            if item is None:
                return None
            matches = [v for v in item.Verbs() if "qing-zip 一键解压" in v.Name.replace("&", "") and label in v.Name]
            return matches[0] if len(matches) == 1 else None

        verb = until(find, f"Shell menu with {label}")
        snapshot[switch] = verb.Name
        verb.DoIt()
        folder = case / (archive.stem + (" (2)" if keep else ""))
        until(lambda: (folder / "photos/end.txt").is_file(), "published terminal file")
        browser.wait("document.querySelector('#oa-task-compact-phase')?.textContent.includes('已完成')")
        files = {p.relative_to(folder).as_posix(): p.read_bytes() for p in folder.rglob("*") if p.is_file()}
        if files != {"photos/end.txt": payload}:
            raise AssertionError("The one-click result did not preserve the final folder and payload")
        browser.screenshot(output / ("quick-keep.png" if keep else "quick-default.png"))

    try:
        browser.start(executable, case / "profile", debug=debug)
        quick_fixture(executable, browser.env, archive, payload)
        original = sha(archive)
        vault = Path(browser.env["LOCALAPPDATA"]) / "OpenBandiZip/passwords.dpapi"
        vault_hash = sha(vault)
        browser.click("[data-view=settings]")
        browser.wait("document.querySelector('#oa-quick-menu')?.disabled === false")
        if browser.evaluate("document.querySelector('#oa-keep-initial').checked"):
            raise AssertionError("Unexpected keep preference on a clean profile")
        browser.click("#oa-quick-menu")
        browser.wait("document.querySelector('#oa-quick-menu:checked:enabled') !== null")
        browser.click("[data-view=files]")
        invoke(False)
        until(lambda: not archive.exists(), "original ZIP moved to the Recycle Bin")
        restore_fixture(shell, archive)
        if sha(archive) != original:
            raise AssertionError("Recycled one-click ZIP did not restore byte-for-byte")
        snapshot["restored_sha256"] = original
        browser.click("[data-view=settings]")
        browser.click("#oa-keep-initial")
        browser.wait("document.querySelector('#oa-keep-initial:checked:enabled') !== null")
        browser.click("[data-view=files]")
        invoke(True)
        if sha(archive) != original or recycled_item(shell, archive) is not None:
            raise AssertionError("The explicit keep choice was not respected")
        if sha(vault) != vault_hash:
            raise AssertionError("Matching saved passwords changed the test vault")
        snapshot.update(kept_sha256=original, intermediate_files=0, distinct_saved_passwords=2,
                        automatic_match_preserved_vault=True)
    finally:
        browser.close()
        if read(verb_key, "QingZipExecutable") == str(executable):
            subprocess.run([str(executable), "--unregister-quick-menu"], check=True, timeout=30)
        if read(settings, "KeepInitialArchive") == "1":
            with winreg.OpenKey(user, settings, 0, winreg.KEY_SET_VALUE) as handle:
                winreg.DeleteValue(handle, "KeepInitialArchive")
    if read(verb_key + r"\command") is not None:
        raise AssertionError("The test menu was not removed")
    snapshot["removed_verb"] = True


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--exe", required=True, type=Path)
    parser.add_argument("--out", required=True, type=Path)
    parser.add_argument("--fixture-location", choices=("runner", "system"), default="runner")
    parser.add_argument("--shell-control", action="store_true")
    args = parser.parse_args()
    if os.name != "nt" or os.environ.get("GITHUB_ACTIONS") != "true" or os.environ.get("RUNNER_ENVIRONMENT") != "github-hosted":
        raise RuntimeError("This test requires a disposable GitHub-hosted Windows desktop")

    from arm_gui_lifecycle import hosted_debug_session
    from win32com.client import Dispatch

    executable = args.exe.resolve(strict=True)
    output = args.out.resolve()
    output.mkdir(parents=True, exist_ok=False)
    gui = runpy.run_path(str(Path(__file__).with_name("check-smart-extraction-gui.py")))
    parent = (Path(os.environ["LOCALAPPDATA"]) / "Temp" if args.fixture_location == "system" else Path(os.environ["RUNNER_TEMP"]))
    if args.fixture_location == "system" and parent.drive.casefold() != os.environ["SystemDrive"].casefold():
        raise AssertionError("The requested system fixture root is not on the OS volume")
    report = {"passed": False, "gui_sha256": gui["sha"](executable), "fixture_volume": parent.drive, "cases": {}}
    try:
        shell = Dispatch("Shell.Application")
        if shell.NameSpace(10) is None:
            raise RuntimeError("The runner does not expose a Recycle Bin namespace")
        with tempfile.TemporaryDirectory(dir=parent, prefix="qing-recycle-", ignore_cleanup_errors=True) as scratch:
            for name in ("selected", "skip", "conflict", "full", "manual-changed", "manual"):
                case = Path(scratch) / name
                case.mkdir()
                with hosted_debug_session(executable, output / f"{name}-desktop-session.json") as debug:
                    exercise(name, executable, case, output, shell, debug, gui, report, args.shell_control)
            case = Path(scratch) / "quick"
            case.mkdir()
            with hosted_debug_session(executable, output / "quick-desktop-session.json") as debug:
                exercise_quick(executable, case, output, shell, debug, gui, report)
        report["passed"] = True
    except Exception as error:
        report["error"] = str(error)
        raise
    finally:
        (output / "receipt.json").write_text(json.dumps(report, ensure_ascii=False, indent=2) + "\n", encoding="utf-8")


if __name__ == "__main__":
    main()
