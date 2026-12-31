"""Read synthetic 0.18 keys from a disposable profile, then restart twice.

The old WebView writes only data invented here. Its database is copied to the
expected relative location in the same disposable profile. The previous
workbench_upgrade test covers old settings controls without artificial keys.
"""
from functools import partial
import json
import shutil
import time

from creation_controls import read_prefs
from host import digest, private_app
from workbench import Access, ROOT, archive, capture, launch, main, require
from workbench_upgrade import BASELINE, ORIGINAL, identity, source_files


def generate(root, mode):
    folder = root / "inputs"
    folder.mkdir()
    names = []
    for index in range(14):
        path = folder / f"history-{index:02d}.zip"
        path.write_bytes(archive({"entry.txt": bytes([index])}))
        names.append(str(path))
    old = [names[0], names[0].replace("\\", "/"), *names[1:]]
    sample = folder / "验收.zip"
    sample.write_bytes(archive({"readme.txt": b"plain text"}))
    editor = folder / "inert.txt"
    editor.write_text("Only an inert path, never launch", encoding="ascii")
    times = {"oa-store-mtime": "on", "oa-store-ctime": "off", "oa-store-atime": "off",
             "oa-archive-time": "latest", "oa-preserve-atime": "off"}
    options = {"method": "LZMA2", "qa-volume": "32", "qa-threads": 4, "oa-dictionary": "64m",
               "oa-solid": "on", "oa-solid-block": "16m", "oa-word-size": "32", "oa-test-after": True}
    presets = [dict(name="交付", format="7z", level="7", levelVersion=2, parameters=options),
               dict(name="日常", format="zip", level=5, levelVersion=1, parameters={"method": "Deflate"})]
    invalid = mode == "fallback"
    explicit = mode == "explicit"
    limits = dict(depth=5, archives=34, files=2345, bytes=3 << 30, reserve_bytes=2 << 30,
                  recovery_directory=None, dedicated_output=invalid)
    prefs = dict(theme="dark", material="unsupported" if invalid else "mica",
                 density="compact", overwrite="overwrite" if invalid else "rename",
                 sameFolder=False, openAfter=False, closeAfter=True, deepExtract=True,
                 deepLimits=limits, listStyle="icons" if explicit else "details",
                 iconSize=610 if invalid else (144 if explicit else 65))
    layout = dict(tree="hidden", status="hidden", toolbar="small")
    columns = [dict(id=key, width=width, visible=visible) for key, width, visible in
               (("name", 244, True), ("comment", 114, False), ("size", 125, True),
                ("packed_size", 98, True), ("modified", 146, True))]
    records = dict(preferences=prefs, profiles=presets, recent=old, columns=columns)
    records.update({"menu-layout": layout, "compression-times": times})
    keys = {"qing-" + k: json.dumps(v, ensure_ascii=False) for k, v in records.items()}
    keys.update({"qing-editor-path": "" if invalid else str(editor), "qing-add-preserve-atime": "true",
                 "qing-remember-extraction-passwords": "off" if invalid else "on",
                 "qing-use-saved-passwords": "off"})
    if explicit or invalid:
        keys["qing-fit-columns"] = "true" if explicit else "false"
    wanted = dict(prefs, tree=False, status=False, toolbar="small", columns=columns, fitColumns=explicit,
                  compressionTimes=times, editor=keys["qing-editor-path"], addPreserve=True,
                  remember=not invalid, recent=[str(sample), *names[:11]],
                  profiles=[dict(presets[0], level=7), presets[1]],
                  iconSize=256 if invalid else (144 if explicit else 80),
                  deepLimits=dict(limits, dedicated_output=False))
    if invalid:
        wanted.update(material="solid", overwrite="error")
    return sample, keys, wanted


def prepare(profile, sample, keys, out, result):
    require(digest(BASELINE) == ORIGINAL, "Baseline package changed")
    rec = result["baseline"] = {"sha256": ORIGINAL}
    with private_app(BASELINE, [sample], profile, rec, webview=True) as app:
        require(app.profile == profile and (profile / ".qing-bench").read_bytes() == b"isolated-v1",
                "Missing private profile marker")
        hwnd = app.hwnd()
        with app.legacy_page() as page:
            page.wait("document.body.innerText.includes('readme.txt')")
            page.settle()
            origin = page.js("location.origin")
            require(origin in ("http://tauri.localhost", "https://tauri.localhost"),
                    "Unexpected application origin")
            rec["origin"] = origin
            install = """(values => {
                localStorage.removeItem('qing-fit-columns');
                for (const [key, value] of Object.entries(values)) localStorage.setItem(key, value);
                return Object.keys(values).every(key => localStorage.getItem(key) === values[key]) &&
                    localStorage.getItem('qing-fit-columns') === (values['qing-fit-columns'] ?? null);
            })("""
            require(page.js(install + json.dumps(keys) + ")") is True, "Fixture seed mismatch")
            # WebView can acknowledge a DOM read before it has presented its first frame.
            page.settle()
            time.sleep(.8)
            capture(app, hwnd, out / "01-original.png", rec)
    copies = [d for d in (profile / "webview").rglob("leveldb")
              if d.parent.name == "Local Storage" and (d / "CURRENT").is_file()]
    require(len(copies) == 1 and copies[0].resolve(strict=True).is_relative_to(profile),
            "Expected one disposable database")
    dest = profile / "local/dev.openarchive.app/EBWebView/Default/Local Storage/leveldb"
    dest.mkdir(parents=True, exist_ok=False)
    for item in copies[0].iterdir():
        require(item.is_file() and item.resolve(strict=True).parent == copies[0],
                "Unexpected legacy profile entry")
        shutil.copyfile(item, dest / item.name)
    rec["database"] = source_files(dest)
    return dest


def verify(profile, expected):
    current = read_prefs(profile)
    mismatch = [k for k, v in expected.items() if k not in current or current[k] != v]
    require(not mismatch, "Incorrect migrated keys: " + ", ".join(mismatch))
    require("useSavedPasswords" not in current and "use-saved-passwords" not in current,
            "Unexpected automatic credential flag")
    return sorted(expected)


def exercise(exe, root, out, result, mode):
    require(root.is_relative_to(ROOT / "evidence") and not any(root.iterdir())
            and exe.is_relative_to(ROOT) and b"QING_ZIP_ISOLATED" in exe.read_bytes(),
            "Expected a private test input and a local isolated build")
    profile = root / "profile"
    sample, keys, wanted = generate(root, mode)
    initial = {p.name: identity(p) for p in sample.parent.iterdir()}
    source = prepare(profile, sample, keys, out, result)
    for i in range(3):
        with launch(exe, [sample], profile, out, result) as w:
            w.wait_for("readme.txt", Access.ENTRY)
            w.wait_for("深色模式" if i == 2 else "跟随系统", Access.BUTTON)
            if i == 1:
                # Change one native preference and check its precedence at
                # the next start, without rewriting the old data store.
                w.button("跟随系统", Access.BUTTON)
                w.button("浅色模式", Access.BUTTON)
                w.wait_for("深色模式", Access.BUTTON)
                wanted["theme"] = "light"
            w.shot(f"0{i + 2}-native")
        require(source_files(source) == result["baseline"]["database"], "Legacy store was modified")
        require({p.name: identity(p) for p in sample.parent.iterdir()} == initial,
                "Inputs or inert editor path changed")
        result.setdefault("checks", []).append(verify(profile, wanted))
    result.update(synthetic_keys=sorted(keys), imported_history=len(wanted["recent"]),
                  fit=wanted["fitColumns"], toolbar=wanted["toolbar"], source_unchanged=True,
                  native_wins=True, size=wanted["iconSize"], overwrite=wanted["overwrite"],
                  material=wanted["material"], no_automatic_use=True)


if __name__ == "__main__":
    raise SystemExit(main({mode: partial(exercise, mode=mode)
                           for mode in ("explicit", "implicit", "fallback")}))
