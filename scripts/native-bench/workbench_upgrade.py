"""Test first launch from a real 0.18 WebView profile, entirely in temp.

Only the original app uses the temporary WebView. Its settings page writes
the source record. The native build never loads a web engine or test page.
"""
import json
import os
from pathlib import Path
import shutil
import time

import win32con as wc

from host import digest, private_app
from workbench import ROOT, Access, TEXT, archive, capture, launch, main, require, until

BASELINE = ROOT/"evidence/baseline/release/qing-zip.exe"
ORIGINAL = "d612aa48da5475686456d88b0f7413105e9864f73a08835574e7afffff2e300d"


def identity(path):
    info = path.stat()
    return dict(device=info.st_dev, index=info.st_ino, created=info.st_birthtime_ns,
                modified=info.st_mtime_ns, size=info.st_size, sha256=digest(path))


def source_files(root):
    return {p.name: digest(p) for p in sorted(root.iterdir()) if p.is_file()}


def original_settings(profile, sample, out, result):
    require(digest(BASELINE) == ORIGINAL, "Expected the recorded release binary")
    row = result["baseline"] = {"sha256": ORIGINAL}
    extra = {}
    if os.environ.get("GITHUB_ACTIONS") == "true" and os.environ.get("RUNNER_ENVIRONMENT") == "github-hosted":
        # WebView discovery in the 0.18 launcher can fail on a service desktop.
        # Select only the machine's installed runtime for this one test process.
        base = Path(os.environ["ProgramFiles(x86)"]) / "Microsoft/EdgeWebView/Application"
        runtimes = list(base.glob("*/msedgewebview2.exe"))
        require(len(runtimes) == 1 and runtimes[0].resolve().is_relative_to(base.resolve()),
                "Expected one installed WebView2 runtime")
        extra["WEBVIEW2_BROWSER_EXECUTABLE_FOLDER"] = str(runtimes[0].parent)
        row["runtime_version"] = runtimes[0].parent.name
    with private_app(BASELINE, [sample], profile, row, webview=True, extra_env=extra) as app:
        h = app.hwnd()
        with app.legacy_page() as page:
            page.wait("Boolean(document.querySelector('button[data-view=settings]'))")
            page.wait("document.body.innerText.includes('冲突.txt')")
            page.settle()
            page.js("document.querySelector('button[data-view=settings]').click()")
            page.wait("!!document.getElementById('qa-defaultconflict')")
            page.settle()
            # Dispatch the real setting's own change listener. Do not write the
            # storage keys directly, or infer successful migration from a theme.
            page.js("""(function() {
                const v = document.getElementById('qa-defaultconflict');
                v.value = 'skip';
                v.dispatchEvent(new Event('change',{bubbles:true}));
                return true;
            })()""")
            page.wait("JSON.parse(localStorage['qing-preferences']).overwrite==='skip'")
            if not page.js("JSON.parse(localStorage['qing-preferences']).theme==='dark'"):
                page.js("""(function(){
                    document.querySelector('button[data-theme=dark]').click();
                    return true;
                })()""")
            page.wait("JSON.parse(localStorage['qing-preferences']).theme==='dark'")
            page.settle()
            row["origin"] = page.js("location.origin")
            row["written"] = page.js("""(function(){
                const v=JSON.parse(localStorage['qing-preferences']);
                return {theme:v.theme,overwrite:v.overwrite,deepLimits:v.deepLimits};
            })()""")
            time.sleep(.8)
            capture(app, h, out/"01-original.png", row)
    matches = [d for d in (profile/"webview").rglob("leveldb")
               if d.parent.name == "Local Storage" and (d/"CURRENT").is_file()]
    require(len(matches)==1 and matches[0].resolve().is_relative_to(profile),
            "Expected one disposable LevelDB")
    target = profile/"local/dev.openarchive.app/EBWebView/Default/Local Storage/leveldb"
    target.mkdir(parents=True, exist_ok=False)
    for p in matches[0].iterdir():
        require(p.is_file() and p.resolve().parent == matches[0], "Unexpected WebView profile entry")
        shutil.copyfile(p, target/p.name)
    row["database"] = source_files(target)
    return target


def migration(exe, root, out, result, *, prepare=original_settings):
    profile = root/"profile"
    archive_path = root/"升级验证.zip"
    original = archive({"冲突.txt": TEXT, "第二项.txt": b"new data"})
    archive_path.write_bytes(original)
    conflict = root/"冲突.txt"
    conflict.write_bytes(b"original file")
    existing = identity(conflict)
    source = prepare(profile, archive_path, out, result)
    native = profile/"local/qing-zip/native/settings-v1.json"
    # Exercise the read-only, keep-original shell entry point before any
    # workbench has been launched. Without import this stops at the conflict.
    with launch(exe, ["--extract-here", archive_path], profile, out, result) as w:
        until(lambda: (root/"第二项.txt").read_bytes() == b"new data", "Missing skipped-conflict output")
        w.wait_for("仅重试已跳过的项目")
        w.shot("02-first-quick")
        published = root/"第二项.txt"
        first_write = identity(published)
        w.button("仅重试已跳过的项目")
        w.wait_for("开始重试")
        w.shot("03-retry-plan")
        w.button("开始重试")
        until(lambda: len(list(root.glob("*.txt"))) >= 3, "Missing numbered output")
        w.wait_for("查看结果")
        w.shot("04-retried")
        outputs = list(root.glob("*.txt"))
        require(len(outputs) == 3, "Retry processed more than the skipped item")
        require(identity(published) == first_write, "Previously saved item was rewritten")
        require(identity(conflict) == existing, "Existing item changed")
        result.update(confirmed_identity=["device","index","created","modified","size","sha256"])
        numbered = next(f for f in outputs if f not in {conflict, published})
        require(numbered.read_bytes() == TEXT,"Numbered item content mismatch")
        result.update(retried_only_skipped=True, original_output_untouched=True)
    require(conflict.read_bytes()==b"original file","Existing file changed")
    require(not native.exists(),"Quick launch persisted a configuration")
    require(source_files(source)==result["baseline"]["database"],"Quick launch changed legacy DB")
    with launch(exe, [archive_path], profile, out, result) as w:
        w.wait_for("第二项.txt", Access.ENTRY)
        w.button("解压到", Access.BUTTON)
        w.wait_for("同名文件 跳过已有文件")
        w.shot("05-first-window")
        w.key(wc.VK_ESCAPE)
    require(archive_path.read_bytes()==original,"Archive changed")
    current = json.loads(native.read_text(encoding="utf-8"))["preferences"]
    old = result["baseline"]["written"]
    if "sameFolder" in old:
        require(current["sameFolder"] == old["sameFolder"], "Smart extraction preference changed")
    for name in ("theme", "overwrite"):
        require(current[name]==old[name], f"{name} not transferred")
    for key, value in old.get("deepLimits", {}).items():
        require(current["deepLimits"][key] == value, f"Lost {key}")
    require(source_files(source)==result["baseline"]["database"],"Workbench changed legacy DB")
    # Once the native preference exists it must win, even though the dark
    # legacy database remains present and readable across every launch.
    with launch(exe, [], profile, out, result) as w:
        w.button("跟随系统", Access.BUTTON)
        w.button("浅色模式", Access.BUTTON)
        w.wait_for("深色模式", Access.BUTTON)
        w.shot("06-native-light")
    with launch(exe, [archive_path], profile, out, result) as w:
        w.wait_for("第二项.txt", Access.ENTRY)
        w.wait_for("深色模式", Access.BUTTON)
        w.button("解压到", Access.BUTTON)
        w.wait_for("同名文件 跳过已有文件")
        w.shot("07-reopened")
        w.key(wc.VK_ESCAPE)
    saved = json.loads(native.read_text(encoding="utf-8"))["preferences"]
    require(saved["theme"] == "light" and saved["overwrite"] == "skip",
            "Legacy preferences superseded the native edit")
    require(source_files(source) == result["baseline"]["database"], "Restart changed legacy DB")
    require(archive_path.read_bytes() == original and identity(conflict) == existing
            and identity(published) == first_write and numbered.read_bytes() == TEXT,
            "Restart changed archive or extraction outputs")
    result.update(restart_theme=saved["theme"], theme=current["theme"], conflict=current["overwrite"],
                  quick_did_not_write=True, source_unchanged=True,
                  original_protected=True, native_profile_created=True)


if __name__ == "__main__":
    raise SystemExit(main({"migration": migration}))
