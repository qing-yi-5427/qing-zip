"""Exercise the current-user Explorer registrations on a disposable Windows runner."""
import argparse
import ctypes
import json
import os
from pathlib import Path
import runpy
import subprocess
import tempfile

installer = runpy.run_path(str(Path(__file__).with_name("check-nsis-upgrade-hosted.py")))
value, check = installer["value"], installer["check"]

APP = r"Software\Classes\Applications\qing-zip.exe"
PROGID = r"Software\Classes\OpenArchive.Archive"
FILES = r"Software\Classes\*\shell\qing-zip-compress-files"
FOLDERS = r"Software\Classes\Directory\shell\qing-zip-compress"
TYPES = (".zip", ".7z", ".rar", ".zipx", ".zst", ".zpaq")
PTR, ULONG, HRESULT = ctypes.c_void_p, ctypes.c_ulong, ctypes.c_long


def com(obj, index, result_type, signature, *args):
    table = ctypes.cast(obj, ctypes.POINTER(ctypes.POINTER(PTR)))[0]
    return ctypes.WINFUNCTYPE(result_type, PTR, *signature)(table[index])(obj, *args)


def recommended(ext, exe):
    """SHAssocEnumHandlers(ASSOC_FILTER_RECOMMENDED), not just the registry."""
    library = ctypes.WinDLL("shell32")
    enum = PTR()
    library.SHAssocEnumHandlers.argtypes = [ctypes.c_wchar_p, ctypes.c_int, ctypes.POINTER(PTR)]
    library.SHAssocEnumHandlers.restype = HRESULT
    check(library.SHAssocEnumHandlers(ext, 1, ctypes.byref(enum)) >= 0 and enum, "no enumerator: " + ext)
    try:
        while True:
            app, count = PTR(), ULONG()
            hr = com(enum, 3, HRESULT, [ULONG, ctypes.POINTER(PTR), ctypes.POINTER(ULONG)],
                     1, ctypes.byref(app), ctypes.byref(count))
            check(hr >= 0, "IEnumAssocHandlers::Next")
            if not app or not count.value:
                return False
            name = PTR()
            try:
                if com(app, 3, HRESULT, [ctypes.POINTER(PTR)], ctypes.byref(name)) >= 0 and name:
                    if os.path.normcase(ctypes.wstring_at(name)) == os.path.normcase(str(exe)):
                        return True
            finally:
                if name:
                    ctypes.windll.ole32.CoTaskMemFree(name)
                com(app, 2, ULONG, [])
    finally:
        com(enum, 2, ULONG, [])


def defaults():
    return [(value(rf"Software\Classes\{ext}", ""),
             value(rf"Software\Microsoft\Windows\CurrentVersion\Explorer\FileExts\{ext}\UserChoice", "ProgId"))
            for ext in TYPES]


def selections(root, probe, exe, report, save):
    one, two = root / "first 甲 & 25%.txt", root / "second [2].bin"
    one.write_bytes(b"one")
    two.write_bytes(b"two")
    folder, other = root / "文件夹 甲", root / "folder 2"
    folder.mkdir()
    other.mkdir()
    (folder / "inside.txt").write_bytes(b"inside")
    for name, a, b in (("files", one, two), ("folders", folder, other),
                       ("folder_file", folder, one), ("file_folder", two, other)):
        proc = subprocess.run([probe, exe, a, b], capture_output=True, timeout=70)
        if proc.returncode:
            raise RuntimeError(f"{name}: {proc.stderr.decode(errors='replace')}")
        evidence = json.loads(proc.stdout)
        check(evidence["advertised_verb"] and evidence["groups_received"] == 1
              and evidence["selection_items"] == evidence["matched_paths"] == 2, name)
        report["forwarding"][name] = evidence
        save()


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    for name in ("exe", "probe", "out"):
        parser.add_argument("--" + name, required=True, type=Path)
    parser.add_argument("--setup", type=Path)
    args = parser.parse_args()
    check(all(os.environ.get(k) == v for k, v in {
        "GITHUB_ACTIONS": "true", "RUNNER_ENVIRONMENT": "github-hosted",
        "RUNNER_OS": "Windows", "RUNNER_ARCH": "X64",
    }.items()), "disposable GitHub-hosted Windows x64 runner required")
    stage = args.exe.resolve(strict=True)
    probe = args.probe.resolve(strict=True)
    check(not any(installer["key_exists"](key) for key in
                  (APP, PROGID, FILES, FOLDERS, installer["ARP"], installer["INSTALL"])),
          "pre-existing qing-zip registration refused")
    args.out.mkdir(parents=True, exist_ok=False)
    report = {"source": os.environ["GITHUB_SHA"], "mode": "installed" if args.setup else "portable",
              "gui_sha256": installer["sha"](stage), "recommended": {}, "forwarding": {}}

    def save():
        (args.out / "receipt.json").write_text(json.dumps(report, indent=2) + "\n", encoding="utf-8")

    save()
    before = defaults()
    with tempfile.TemporaryDirectory(prefix="qz-menu-", dir=os.environ["RUNNER_TEMP"]) as temp:
        root = Path(temp)
        if args.setup:
            target = Path(os.environ["LOCALAPPDATA"]) / "Programs" / "qing-zip"
            programs = value(r"Software\Microsoft\Windows\CurrentVersion\Explorer\Shell Folders", "Programs")
            check(target.is_absolute() and not os.path.lexists(target) and programs
                  and not os.path.lexists(Path(programs) / "qing-zip"), "installation location already used")
            installer["run"]([args.setup.resolve(strict=True), "/S"], root)
            exe = target / "qing-zip.exe"
            check(installer["sha"](exe) == report["gui_sha256"], "fresh installation does not match")
        else:
            exe = stage
            for switch in ("--install-open-with", "--register-compression-menus"):
                installer["run"]([exe, switch], root)
        try:
            for key in (APP, PROGID):
                check(value(key + r"\shell\open\command", "") == f'"{exe}" "%1"', "unexpected open command")
            for key in (FILES, FOLDERS):
                check(value(key, "MultiSelectModel") == "Player", "missing multi-select model")
                check(value(key + r"\command", "DelegateExecute"), "missing delegate")
            check(defaults() == before, "registration changed Windows defaults")
            ole = ctypes.OleDLL("ole32")
            ole.CoInitializeEx(None, 2)
            try:
                for ext in (*TYPES, ".txt"):
                    included = ext in TYPES
                    check((value(APP + r"\SupportedTypes", ext) == "") == included, "SupportedTypes " + ext)
                    report["recommended"][ext] = recommended(ext, exe)
                    save()
                    check(report["recommended"][ext] == included, "Open With " + ext)
            finally:
                ctypes.windll.ole32.CoUninitialize()
            selections(root, probe, exe, report, save)
        finally:
            if args.setup:
                installer["uninstall"](target, root)
            else:
                for switch in ("--unregister-compress-menu", "--unregister-folder-menu", "--unregister-owned-associations"):
                    installer["run"]([exe, switch], root)
        for key in (APP, PROGID):
            check(value(key + r"\shell\open\command", "") is None, "retained handler after removal")
        for key in (FILES, FOLDERS):
            check(value(key + r"\command", "DelegateExecute") is None, "retained delegate after removal")
        check(defaults() == before, "removal changed Windows defaults")
        report.update(defaults_unchanged=True, owned_commands_removed=True)
        save()
    print(json.dumps(report))


if __name__ == "__main__":
    main()
