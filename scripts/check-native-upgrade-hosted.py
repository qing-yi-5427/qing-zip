"""Audit a pinned x64 upgrade offline. Real installation is hosted-only and opt-in.

Never run the execution branch on an existing desktop. See docs/native/upgrade-hosted.md.
"""
from __future__ import annotations

import argparse
import json
import os
from pathlib import Path
import re
import runpy
import shutil
import stat
import subprocess
import sys
import tempfile
import time
import zipfile

from native_build import ROOT, sha
from native_installer import OLD_SETUP, OLD_PORTABLE, extract_legacy

AUDIT = runpy.run_path(str(ROOT / "scripts/check-native-upgrade.py"))
OLD, NEW = "0.18.0", "0.20.13"
LEGACY = {
    "qing-zip-0.18.0-setup.exe": OLD_SETUP,
    "qing-zip-0.18.0-portable.zip": OLD_PORTABLE,
    "qing-zip-0.18.0-setup.exe.sha256": "96f598c9df671ac294862a7b53ecb5f837d0fb16b706f601ee8a367787d83ef2",
    "qing-zip-0.18.0-portable.zip.sha256": "6411bb470118009de0446dd4bb7c4cb8ecce0a99d6266e50af9eb8ece2d8b78f",
}
SETUP = f"qing-zip-{NEW}-setup.exe"
ARP = r"Software\Microsoft\Windows\CurrentVersion\Uninstall\qing-zip"
INSTALL = r"Software\qing-zip\Installer"
LINKS = INSTALL + r"\Shortcuts"
REGISTERED = r"Software\RegisteredApplications"
CLASSES = r"Software\Classes"
PROGIDS = ("OpenArchive.Archive", "QingZip.Zip.1", "QingZip.SevenZip.1",
           "QingZip.Rar.1", "QingZip.Tar.1", "QingZip.Archive.1")
FILE_ID = "{B1031E9C-F2AA-4658-8932-E2596415A942}"
FOLDER_ID = "{52147F90-2800-4780-B909-A5ACD9772BC3}"
HANDLERS = (*PROGIDS, r"Applications\qing-zip.exe", r"*\shell\qing-zip",
            r"*\shell\qing-zip-compress-files", r"*\shell\qing-zip-quick-extract",
            r"Directory\shell\qing-zip-compress",
            "CLSID\\" + FOLDER_ID, "CLSID\\" + FILE_ID)
CAPS = r"Software\OpenArchive\Capabilities"
OWNER = r"Software\OpenArchive\Associations"
APPLICATION = CLASSES + r"\Applications\qing-zip.exe"
KEEP = (r"Software\OpenArchive\Extraction", "KeepInitialArchive")
# Fixed 0.18.0 x64 contract. Test against the native source as well, so a
# dropped extension cannot silently disappear from the upgrade assertions.
COMMON = frozenset(""".zip .7z .rar .zipx .tar .gz .gzip .bz2 .bzip2 .xz .tgz .tbz
                      .tbz2 .txz .tzst .tlz .zst .zstd .cab .lzh .lha .ace .egg .alz .zpaq""".split())
EXTENSIONS = COMMON | frozenset(""".iso .wim .asar .br .lz4 .lz5 .liz .lizard .brotli .aes
                                  .lz .uu .uue .xxe .pma .daa .isz .wasm .romfs .ufs .ufs2 .zealfs""".split())


def check(ok, message):
    if not ok:
        raise ValueError(message)


def check_catalog():
    for name, file, expected in (("EXTENSIONS", "associations.rs", EXTENSIONS),
                                 ("COMMON", "associations/open_with.rs", COMMON)):
        source = (ROOT / "qzip-gui/src" / file).read_text("utf8")
        found = re.search(rf"const {name}: .*?= &\[(.*?)\];", source, re.S)
        check(found, f"Unrecognized native {name} catalog")
        entries = json.loads("[" + found.group(1).strip().removesuffix(",") + "]")
        check(sorted(entries) == sorted(expected), f"Unexpected native {name} catalog")


def audit(candidate, legacy, pin, report):
    """No winreg, shell APIs, executable under test or writes to package trees."""
    build = AUDIT["load_candidate"](candidate, pin, False, report)
    check(build["version"] == NEW, "Unexpected native version")
    check_catalog()
    planned = routes(candidate, True)
    report["route_plan"] = dict(formats=len(EXTENSIONS), selected=len(COMMON),
                                fields=len(planned), required=sum(v is not None for v in planned.values()))
    check(all(sha(legacy / key) == digest for key, digest in LEGACY.items()),
          "Unexpected legacy release or checksum bytes")
    with tempfile.TemporaryDirectory(prefix="qing-check-media-") as temp:
        work = Path(temp).resolve(strict=True)
        check(work == Path(temp).absolute(), "Redirected unpack location")
        old = extract_legacy(legacy, work / "legacy")
        new = AUDIT["extract_candidate"](candidate, build, work)
    report.update(legacy=LEGACY, previous=OLD, before=len(old), after=len(new),
                  retired=sorted(old.keys() - new.keys()), added=sorted(new.keys() - old.keys()),
                  old_uninstaller=old["Uninstall.exe"], new_uninstaller=new["Uninstall.exe"])
    return old, new


def authorization(env, pin):
    # Environment assertions are an additional refusal, never host attestation.
    required = {"GITHUB_ACTIONS": "true", "GITHUB_EVENT_NAME": "workflow_dispatch",
                "RUNNER_ENVIRONMENT": "github-hosted", "RUNNER_OS": "Windows",
                "RUNNER_ARCH": "X64", "PROCESSOR_ARCHITECTURE": "AMD64",
                "QING_ZIP_DISPOSABLE_UPGRADE": pin}
    check(re.fullmatch("[0-9a-f]{64}", pin) and "QING_ZIP_ISOLATED" not in env
          and all(env.get(name) == expected for name, expected in required.items())
          and all(env.get(name) for name in ("RUNNER_TEMP", "GITHUB_WORKSPACE", "ImageOS")),
          "Requires a fresh, manually approved GitHub-hosted Windows x64 job and matching pin")


def registration(root, version, files):
    # winreg.QueryValueEx returns (data, type). Check both, including REG_DWORD.
    remove = f'"{root}\\Uninstall.exe"'
    values = {"DisplayName": "qing-zip", "DisplayVersion": version,
              "InstallLocation": str(root), "DisplayIcon": str(root) + r"\qing-zip.exe,0",
              "UninstallString": remove, "QuietUninstallString": remove + " /S",
              "URLInfoAbout": "https://github.com/qing-yi-5427/qing-zip"}
    slots = {(ARP, field): (text, 1) for field, text in values.items()}
    slots.update({(ARP, "NoModify"): (1, 4), (ARP, "NoRepair"): (1, 4),
                  (INSTALL, "InstallDir"): (str(root), 1)})
    if version == NEW:
        catalog = "".join(f"{digest}  {name}\n" for name, digest in sorted(files.items()))
        slots[INSTALL, "NativePackageFiles"] = (catalog, 1)
    return slots


def check_snapshot(actual, expected, values, wanted):
    check(actual == expected, "Installed files, user samples or retired files differ")
    check(values == wanted, "Installation ownership, type, version or receipt differs")


def check_exit(code):
    check(code in (0, 3), "Installation or removal failed")
    return code == 0


def plain(path, *, directory=False):
    info = path.lstat()
    check(not (info.st_file_attributes & stat.FILE_ATTRIBUTE_REPARSE_POINT)
          and (stat.S_ISDIR(info.st_mode) if directory else
               stat.S_ISREG(info.st_mode) and info.st_nlink == 1), "Unexpected filesystem entry")


def local(path):
    check(path.is_absolute() and re.fullmatch("[A-Za-z]:", path.drive) and ".." not in path.parts
          and path.resolve(strict=True) == path, "Expected a local nonredirected location")
    plain(path, directory=True)
    return path


def inventory(root, allowed):
    """Reject unknown occupants before hashing and never follow a redirect."""
    actual = {}

    def visit(folder):
        plain(folder, directory=True)
        for path in folder.iterdir():
            name = path.relative_to(root).as_posix()
            if name in allowed:
                plain(path)
                actual[name] = sha(path)
            else:
                check(any(p.startswith(name + "/") for p in allowed), "Unrecognized occupant")
                visit(path)

    visit(root)
    return actual


def routes(app, present, *, selected=COMMON, files=True, folders=True, keep=None):
    """Expected values for an owned 0.18.0 install, without a qing-zip default.

    The hosted run uses only the factory choices. Other independent selections
    are synthetic test inputs, never inferred from the state under inspection.
    None means a value must be absent, not just empty or of another type.
    """
    check(selected <= EXTENSIONS and all(type(v) is bool for v in (present, files, folders))
          and (keep is None or type(keep) is bool), "Invalid original choices")
    exe = str(app / "qing-zip.exe")
    icon = f'"{exe}",0'
    command = f'"{exe}" "%1"'
    shared = CLASSES + "\\" + PROGIDS[0]
    expected = {}

    def strings(root, enabled, **entries):
        for field, text in entries.items():
            expected[root, field] = (text, 1) if enabled else None

    def dispatch(verb, delegate=None):
        for field in ("ExplorerCommandHandler", "CommandStateHandler", "SubCommands",
                      "ExtendedSubCommandsKey"):
            expected[verb, field] = None
        expected[verb + r"\command", "DelegateExecute"] = (delegate, 1) if delegate else None

    # Unchecking every format leaves the preference and old ownership marker.
    # Removing an active installation retires its shared handler instead.
    active = present and bool(selected)
    strings(OWNER, present or not selected, ManagedBy="OpenArchive.Associations.v1")
    strings(OWNER, not selected, OpenWithDisabled="1")
    strings(REGISTERED, active, **{"qing-zip": CAPS})
    strings(CAPS, active, ApplicationName="qing-zip", ApplicationDescription="本地压缩与解压工具",
            ApplicationIcon=icon)
    strings(APPLICATION, active, QingZipExecutable=exe, FriendlyAppName="qing-zip")
    strings(shared, active, **{"": "qing-zip 压缩文件"})
    for handler in (shared, APPLICATION):
        strings(handler + r"\DefaultIcon", active, **{"": icon})
        strings(handler + r"\shell\open\command", active, **{"": command})
        dispatch(handler + r"\shell\open")
    for ext in sorted(EXTENSIONS):
        enabled = present and ext in selected
        expected[CAPS + r"\FileAssociations", ext] = (PROGIDS[0], 1) if enabled else None
        expected[APPLICATION + r"\SupportedTypes", ext] = ("", 1) if enabled else None
        # Setup must not opt into format-specific icons on the user's behalf.
        for program in PROGIDS:
            expected[rf"{CLASSES}\{ext}\OpenWithProgids", program] = (
                (b"", 0) if enabled and program == PROGIDS[0] else None)
    for program in PROGIDS[1:]:
        root = CLASSES + "\\" + program
        for suffix, field in (("", ""), ("", "QingZipExecutable"), (r"\DefaultIcon", ""),
                              (r"\shell\open\command", "")):
            expected[root + suffix, field] = None

    for folder, enabled, clsid in ((False, files, FILE_ID), (True, folders, FOLDER_ID)):
        on = present and enabled
        verb = CLASSES + (r"\Directory\shell\qing-zip-compress" if folder else
                          r"\*\shell\qing-zip-compress-files")
        server = CLASSES + "\\CLSID\\" + clsid
        local = server + r"\LocalServer32"
        option = "--shell-compress-folder-server" if folder else "--shell-compress-server"
        strings(server, on, QingZipExecutable=exe)
        strings(local, on, **{"": f'"{exe}" {option}'})
        strings(verb, on, QingZipExecutable=exe, Icon=icon, MultiSelectModel="Player",
                **{"" if folder else "MUIVerb": "用 qing-zip 压缩…"})
        dispatch(verb, clsid if on else None)
        strings(verb + r"\command", on and folder, **{"": f'"{exe}" --compress-folder "%1"'})
        expected[server, "AppID"] = expected[local, "ServerExecutable"] = None
        for suffix in ("InprocServer32", "InprocHandler32", "TreatAs", "AutoTreatAs"):
            expected[server + "\\" + suffix, ""] = None

    # Neither optional shell verb is selected by a silent factory install.
    for name in ("qing-zip", "qing-zip-quick-extract"):
        verb = CLASSES + "\\*\\shell\\" + name
        dispatch(verb)
        expected[verb + r"\command", ""] = None
        for field in ("", "MUIVerb", "Icon", "QingZipExecutable", "NeverDefault",
                      "MultiSelectModel", "AppliesTo"):
            expected[verb, field] = None
    expected[KEEP] = None if keep is None else ("1" if keep else "0", 1)
    return expected


class Registry:
    """Read-only queries. Imported only on a disposable hosted runner."""
    def __init__(self):
        import winreg
        self.api = winreg

    def read(self, path, field=None, *, machine=False, view32=False):
        api = self.api
        access = api.KEY_READ | (api.KEY_WOW64_32KEY if view32 else api.KEY_WOW64_64KEY)
        base = api.HKEY_LOCAL_MACHINE if machine else api.HKEY_CURRENT_USER
        try:
            with api.OpenKey(base, path, 0, access) as key:
                return True if field is None else api.QueryValueEx(key, field)
        except FileNotFoundError:
            return None

    def require_fresh(self):
        keys = [ARP, r"Software\qing-zip", r"Software\OpenArchive",
                *(CLASSES + "\\" + name for name in HANDLERS)]
        for machine in (False, True):
            for view32 in (False, True):
                check(not any(self.read(k, machine=machine, view32=view32) for k in keys)
                      and self.read(REGISTERED, "qing-zip", machine=machine, view32=view32) is None,
                      "Existing registration, association or menu")

    def check_routes(self, app, present, **choices):
        expected = routes(app, present, **choices)
        for (path, field), wanted in expected.items():
            actual = self.read(path, field)
            # winreg can return None as the payload of an empty REG_NONE.
            # A missing value returns bare None and must remain distinguishable.
            check(actual == wanted or (wanted == (b"", 0) and actual == (None, 0)),
                  f"Unexpected shell route: {path} [{field}]")
        return len(expected)

    def defaults(self):
        return {(ext, name): self.read(path, name)
                for ext in sorted(EXTENSIONS)
                for path, name in [(CLASSES + "\\" + ext, ""),
                                   (rf"Software\Microsoft\Windows\CurrentVersion\Explorer\FileExts\{ext}\UserChoice", "ProgId")]}


def shortcut_paths(reg):
    key = r"Software\Microsoft\Windows\CurrentVersion\Explorer\Shell Folders"
    programs = local(Path(reg.read(key, "Programs")[0]))
    desktop = local(Path(reg.read(key, "Desktop")[0]))
    roaming = local(Path(os.environ["APPDATA"]))
    user = local(Path(os.environ["USERPROFILE"]))
    check(programs == roaming / "Microsoft/Windows/Start Menu/Programs"
          and desktop == user / "Desktop" and roaming == user / "AppData/Roaming"
          and local(Path(os.environ["LOCALAPPDATA"])) == user / "AppData/Local",
          "Unexpected user folders")
    return programs / "qing-zip", desktop / "qing-zip.lnk"


def check_links(reg, links, app, present):
    for slot, file in (("start", "qing-zip.lnk"), ("uninstall", "卸载.lnk")):
        path = links / file
        stamp = reg.read(LINKS, slot)
        if present:
            plain(links, directory=True)
            plain(path)
            prefix = f"{app / 'qing-zip.exe'}\0{path}\0".encode("utf-16-le")
            check(0 < path.stat().st_size <= 32768
                  and stamp and stamp[1] == 3 and stamp[0].startswith(prefix)
                  and stamp[0][len(prefix) + 12:] == path.read_bytes(), "Shortcut stamp changed")
        else:
            check(not os.path.lexists(path) and stamp is None, "Owned shortcut survived removal")


def execute_hosted(candidate, legacy, old, new, report):
    authorization(os.environ, report["build_sha256"])
    check(os.name == "nt" and sys.maxsize > 2**32, "Requires 64-bit Windows Python")
    scratch = local(Path(os.environ["RUNNER_TEMP"]))
    check(scratch.name == "_temp" and ROOT == local(Path(os.environ["GITHUB_WORKSPACE"]))
          and ROOT.is_relative_to(scratch.parent) and not ROOT.is_relative_to(scratch),
          "Unexpected hosted workspace")
    reg = Registry()
    reg.require_fresh()
    links, desktop = shortcut_paths(reg)
    default = Path(os.environ["LOCALAPPDATA"]) / "Programs/qing-zip"
    untouched = [default, desktop, *(Path(os.environ[key]) / name
                 for key in ("APPDATA", "LOCALAPPDATA") for name in ("qing-zip", "dev.openarchive.app"))]
    check(not any(os.path.lexists(p) for p in [links, *untouched]), "Existing installation or data")
    defaults = reg.defaults()
    check(not any(reg.read(rf"{CLASSES}\{ext}\OpenWithProgids", progid)
                  for ext, field in defaults if not field for progid in PROGIDS), "Existing format handlers")
    check(not any(v and str(v[0]).casefold().startswith(("openarchive.", "qingzip.", "applications\\qing-zip"))
                  for v in defaults.values()), "Existing default handler")
    # Never accept a user-supplied install path, adopt an old install or
    # resume another job. The VM owns these files on both failure and success.
    root = local(Path(tempfile.mkdtemp(prefix="qing-accept-", dir=scratch)))
    check(root.parent == scratch and re.fullmatch(r"[a-zA-Z]:\\[a-zA-Z0-9_\\-]+", str(root)),
          "Unsupported NSIS /D path")
    app = root / "app"
    app.mkdir()
    identity = app.stat()
    media = root / "media"
    media.mkdir()
    first, second = media / "old.exe", media / "new.exe"
    upgrade_sha = report["artifacts"][SETUP]["sha256"]
    for path, dest in ((legacy / "qing-zip-0.18.0-setup.exe", first), (candidate / SETUP, second)):
        plain(path)
        with path.open("rb") as src, dest.open("xb") as output:
            shutil.copyfileobj(src, output)
    outside = root / "outside.txt"
    with outside.open("xb") as output:
        output.write(b"preserve me")
    saved = sha(outside)
    slots = registration(app, NEW, new)
    personal = {}
    allowed = set(old) | set(new)
    checks = report["checks"] = []

    def observe(version, files, complete=True):
        local(root)
        check(os.path.samestat(local(app).stat(), identity), "Installation root changed")
        plain(outside)
        check(not any(os.path.lexists(p) for p in untouched) and sha(outside) == saved,
              "Unexpected profile, installation or outside change")
        check(defaults == reg.defaults(), "Default associations changed")
        actual = {slot: v for slot in slots if (v := reg.read(*slot)) is not None}
        wanted = registration(app, version, files) if version else {}
        check_snapshot(inventory(app, allowed), files | personal, actual, wanted)
        if not complete:
            report["status"] = "integration-incomplete"
            raise ValueError("Managed files and installation records verified, optional integration failed")
        report.setdefault("route_checks", []).append(reg.check_routes(app, bool(version)))
        check_links(reg, links, app, bool(version))

    def run(name, binary, digest, *args):
        local(media)
        check(set(media.iterdir()) == {first, second}, "Unexpected installation media")
        plain(binary)
        check(sha(binary) == digest, "Executable changed before launch")
        code = subprocess.run([binary, *args], cwd=root, stdin=subprocess.DEVNULL,
                              check=False, timeout=180).returncode
        report.setdefault("exit_codes", {})[name] = code
        return check_exit(code)

    options = ("/S", f"/D={app}")
    reg.require_fresh()
    observe(None, {})
    check(not os.path.lexists(links) and not any(app.iterdir()), "Occupied install target")
    complete = run("legacy", first, OLD_SETUP, *options)
    check(complete, "Unexpected legacy installer result")
    observe(OLD, old)
    checks.append("verified_fresh_legacy")
    # Synthetic files are the only permitted extras. A pre-existing file
    # cannot enter this allowlist. No second execution after an error.
    user = app / "个人资料"
    user.mkdir()
    with (user / "keep.txt").open("xb") as output:
        output.write(b"personal")
    with zipfile.ZipFile(user / "样本.zip", "x") as z:
        z.writestr("sample.txt", b"ordinary")
    personal = {f"个人资料/{n}": sha(user / n) for n in ("keep.txt", "样本.zip")}
    report["synthetic_files"] = {**personal, "outside.txt": saved}
    allowed.update(personal)
    observe(OLD, old)
    complete = run("upgrade", second, upgrade_sha, *options)
    observe(NEW, new, complete)
    checks.append("verified_upgrade_and_user_files")
    complete = run("uninstall", app / "Uninstall.exe", new["Uninstall.exe"], "/S")
    # NSIS can return from the stub before the temporary child has finished.
    deadline = time.monotonic() + 90
    while (os.path.lexists(app / "Uninstall.exe") or os.path.lexists(app / ".qing-zip.pending")
           or any(reg.read(*slot) is not None for slot in slots)):
        check(time.monotonic() < deadline, "Timed out waiting for removal")
        time.sleep(.25)
    observe(None, {}, complete)
    checks.append("verified_removal_and_user_files")


def arguments(argv=None):
    parser = argparse.ArgumentParser(description=__doc__, allow_abbrev=False)
    for key in ("candidate", "legacy-dist", "out"):
        parser.add_argument("--" + key, type=Path, required=True)
    parser.add_argument("--sha256", required=True, help="Trusted SHA-256 of candidate build.json")
    parser.add_argument("--execute", action="store_true", help="Real hosted installation, separate approval required")
    return parser.parse_args(argv)


def main():
    args = arguments()
    pin = args.sha256.lower()
    if args.execute:
        authorization(os.environ, pin)
    candidate = args.candidate.resolve(strict=True)
    legacy = args.legacy_dist.resolve(strict=True)
    out = args.out.resolve()
    if args.execute:
        check(out.is_relative_to(ROOT / "evidence"), "Use a new evidence directory in this checkout")
    check(not any(out.is_relative_to(d) for d in (candidate, legacy)), "Evidence inside packages")
    out.mkdir(exist_ok=False)
    report = dict(mode="hosted" if args.execute else "offline", status="failed",
                  harness_sha256=sha(Path(__file__)))
    try:
        old, new = audit(candidate, legacy, pin, report)
        if args.execute:
            execute_hosted(candidate, legacy, old, new, report)
            report["status"] = "passed"
        else:
            report["status"] = "offline-verified"
    except Exception as error:
        report["error"] = str(error) if isinstance(error, ValueError) else type(error).__name__
        raise
    finally:
        with (out / "receipt.json").open("x", encoding="utf8") as stream:
            json.dump(report, stream, indent=2, ensure_ascii=False)
    print(report["status"], OLD, NEW, len(old), len(new))


if __name__ == "__main__":
    main()
