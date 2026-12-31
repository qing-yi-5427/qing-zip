"""Build a per-user installer and inspect its payload without running Setup."""
from __future__ import annotations

import os
from pathlib import Path, PurePosixPath
import re
import shutil
import subprocess
import tempfile
import tomllib

from audit_pe_security import hardened_issues, imports, inspect, needs_private_runtime
from native_build import (BANNED_DLLS, ROOT, IMAGES, MANIFESTS, TARGET, package_images,
                          check_hardening, check_build_paths, distribution_env, dependency_graph,
                          icon_images, numeric_version, sha)
from native_icons import verify_icons
from native_nsis import EMBEDDED, check_embedded, checked_version
from x64_runtime import x64_runtime_files

DEPLOY = ROOT / "scripts/native-deploy"
OLD_SETUP = "68632ad3ee7c42661c5da317454b82a9a9ed09031049358f9b186da01b58da31"
OLD_PORTABLE = "e6d55f047ec85f04ecad13f70096c6efdca5aeabc6af104212f83519cbae6d2a"
GUARD = "$PLUGINSDIR/qing-deploy.exe"
PLUGINS = set(EMBEDDED)
PAYLOAD = "$PLUGINSDIR/payload/"
INSTALL = ("--install-native-shortcut", "--install-native-open-with", "--upgrade-folder-menu",
           "--upgrade-native-quick-menu",
           "--install-native-shortcut", "--install-native-shortcut", "--install-compression-menus",
           "--register-open-menu", "--install-quick-menu")
UNINSTALL = ("--unregister-owned-associations", "--unregister-compress-menu",
             "--unregister-quick-menu", "--unregister-open-menu",
             "--unregister-folder-menu", "--uninstall-native-shortcuts")
OUTPUT = r'SetOutPath "$INSTDIR"'
SHORTCUTS = (r'CreateDirectory "$SMPROGRAMS\qing-zip"',
             r'CreateShortCut "$PLUGINSDIR\start.lnk" "$INSTDIR\qing-zip.exe"',
             r'CreateShortCut "$PLUGINSDIR\uninstall.lnk" "$INSTDIR\Uninstall.exe"',
             r'CreateShortCut "$PLUGINSDIR\desktop.lnk" "$INSTDIR\qing-zip.exe"')
REPORT = "Section -NativeIntegrationReport"
PARTIAL = "SetErrorLevel 3"
UNINSTALL_SECTION = 'Section "Uninstall"'
SKIP = ('StrCmp $R1 "2" native_skip_application', "native_skip_application:")
CLEANUP_FLAG = "StrCpy $NativeCleanupIssues 1"
CLEANUP_REPORT = 'StrCmp $NativeCleanupIssues "1" 0 native_uninstall_done'
PREPARE = (r'IfFileExists "$INSTDIR\qing-zip.exe" 0 native_missing_directory',
           r'IfFileExists "$INSTDIR\Uninstall.exe" 0 native_missing_directory',
           OUTPUT, "IfErrors 0 native_shortcuts_ready", "native_missing_directory:",
           "native_shortcuts_ready:")
UNINSTALLER = r'WriteUninstaller "$PLUGINSDIR\payload\Uninstall.exe"'
OLD_LOCATION = r"Software\Microsoft\Windows\CurrentVersion\Uninstall\qing-zip"
QUICK_READS = (f'ReadRegStr $NativeOldVersion HKCU "{OLD_LOCATION}" "DisplayVersion"',
               f'ReadRegStr $NativeOldRoot HKCU "{OLD_LOCATION}" "InstallLocation"')
QUICK_GATE = ('StrCmpS $NativeOldVersion "0.18.0" 0 native_quick_upgrade_done',
              'StrCmpS $NativeOldRoot "$INSTDIR" 0 native_quick_upgrade_done')
QUICK_DONE = "native_quick_upgrade_done:"
QUICK_BLOCK = "StrCpy $NativeQuickBlocked 1"
QUICK_SKIP = 'StrCmp $NativeQuickBlocked "1" native_quick_option_done'
QUICK_OPTION_DONE = "native_quick_option_done:"


def reviewed_menu_defaults(source):
    """Check literal slot and condition pairs before LogicLib expands them."""
    if source.count("Function SetCompressionDefault") != 1:
        raise ValueError("Missing the installer menu default decision")
    body = source.split("Function SetCompressionDefault", 1)[1].split("FunctionEnd", 1)[0]
    lines = [line.strip() for line in body.splitlines()
             if line.strip() and not line.lstrip().startswith(";")]
    folder = r"Software\Classes\Directory\shell\qing-zip-compress"
    folder_class = r"Software\Classes\CLSID\{52147F90-2800-4780-B909-A5ACD9772BC3}"
    file_class = r"Software\Classes\CLSID\{B1031E9C-F2AA-4658-8932-E2596415A942}"
    records = [
        (r"Software\Microsoft\Windows\CurrentVersion\Uninstall\${PRODUCT_KEY}", "DisplayVersion"),
        (r"Software\Classes\*\shell\qing-zip-compress-files", "QingZipExecutable"),
        (folder + r"\command", ""),
        (folder, "QingZipExecutable"),
        (folder_class, "QingZipExecutable"),
        (file_class, "QingZipExecutable"),
        (folder_class + r"\LocalServer32", ""),
        (file_class + r"\LocalServer32", ""),
    ]
    reads = [f'ReadRegStr ${n} HKCU "{key}" "{name}"' for n, (key, name) in enumerate(records)]
    gates = ['${If} $0 == ""', *['${AndIf} $' + str(n) + ' == ""' for n in range(1, len(records))]]
    native = "!ifdef NATIVE_GPUI"
    if lines != [*reads[:3], native, *reads[3:], "!endif",
                 *gates[:3], native, *gates[3:], "!endif",
                 "!insertmacro SelectSection ${Compress}", "${EndIf}", "ClearErrors"]:
        raise ValueError("Automatic compression selection must preserve existing or partial menu owners")
    if source.count(REPORT) != 1:
        raise ValueError("Missing native integration report")
    body = source.split(REPORT, 1)[1].split("SectionEnd", 1)[0]
    lines = [line.strip() for line in body.splitlines()
             if line.strip() and not line.lstrip().startswith(";")]
    if (not lines or lines[0] != '${If} $NativeIntegrationIssues != ""' or lines[-1] != "${EndIf}"
            or lines.count(PARTIAL) != 1 or any(line.startswith("${Else") for line in lines)):
        raise ValueError("Only a partial installation may set the integration warning status")


def expected_commands():
    def quoted(path):
        return r'$\"' + path + r'$\"'

    gui = quoted(r"$INSTDIR\qing-zip.exe")
    deploy = quoted(r"$PLUGINSDIR\qing-deploy.exe")
    yield f'Exec "{gui}"'  # Explicit opt-in on the completion page.
    slots = iter(("start", "uninstall", "desktop"))
    for action in ("install", *INSTALL, "check", *UNINSTALL, "remove"):
        if action in ("install", "check", "remove"):
            yield f"nsExec::ExecToLog '{deploy} {action} {quoted('$INSTDIR')}'"
        elif action == "--install-native-shortcut":
            slot = next(slots)
            link = quoted(rf"$PLUGINSDIR\{slot}.lnk")
            yield f"ExecWait '{gui} {action} {slot} {link}' $0"
        else:
            kind = "ExecToStack" if action in UNINSTALL else "ExecToLog"
            yield f"nsExec::{kind} '{gui} {action}'"


def reviewed_actions(script):
    """Review only the compiled native branch, after resolving the shared NSIS macros."""
    lines = [line.strip() for line in script.splitlines() if line.strip()]
    if lines.count("RequestExecutionLevel user") != 1 or lines.count("SetRegView 64") != 2:
        raise ValueError("Expected a per-user x64 package with a staged uninstaller")
    commands, shortcuts = [], []
    output = None
    for line in lines:
        op = line.split(maxsplit=1)[0].casefold()
        if op == "setoutpath":
            temporary = re.fullmatch(r'SetOutPath "\$PLUGINSDIR(?:\\payload(?:\\[\w.-]+)*)?"', line)
            if line != OUTPUT and (not temporary or any(
                    p.endswith(".") for p in line[:-1].split("\\")[1:])):
                raise ValueError(f"Unreviewed output directory: {line}")
            output = line
        if op == "file":
            wizard = line.startswith(r'File "/oname=$PLUGINSDIR\modern-wizard.bmp" ')
            guard = output == r'SetOutPath "$PLUGINSDIR"' and line.startswith(
                r'File "/oname=qing-deploy.exe" ')
            payload = (output and output.startswith(r'SetOutPath "$PLUGINSDIR\payload')
                       and re.fullmatch(r'File "[A-Za-z]:\\[^"]+"', line))
            if not (wizard or guard or payload):
                raise ValueError(f"Unreviewed installer extraction: {line}")
        if (op.startswith(("writereg", "deletereg")) or op in ("regdll", "unregdll", "rename", "copyfiles")
                or op == "delete" and line != r'Delete "$PLUGINSDIR\deploy.ini"'
                or op == "rmdir" and line not in (r'RMDir "$INSTDIR"', r'RMDir "$SMPROGRAMS\qing-zip"')
                or op == "writeuninstaller" and line != UNINSTALLER
                or op == "strcpy" and line.split()[1].upper() == "$OUTDIR"):
            raise ValueError(f"Direct NSIS change outside reviewed helper: {line}")
        if op in ("createdirectory", "createshortcut"):
            if output != OUTPUT:
                raise ValueError("Shortcut working directory must be the deployed application")
            shortcuts.append(line)
        if op.startswith(("exec", "nsexec::")):
            commands.append(line)
    if commands != list(expected_commands()) or shortcuts != list(SHORTCUTS):
        raise ValueError(f"Unexpected deployment or integration sequence: {commands}")
    # Keep the successful deployment ahead of the first permanent working
    # directory. Code 2 is the helper's explicit "do not run the app" result.
    order = [UNINSTALLER, *QUICK_READS]
    templates = iter(SHORTCUTS[1:])
    for command in commands[1:]:  # The first command is the optional MUI finish-page launch.
        if "--install-native-shortcut" in command:
            order.append(next(templates))
        elif "--upgrade-native-quick-menu" in command:
            order.extend(QUICK_GATE)
        elif "--install-quick-menu" in command:
            order.append(QUICK_SKIP)
        elif " check " in command:
            order.extend((REPORT, UNINSTALL_SECTION))
        elif " remove " in command:
            order.extend(("Goto native_remove_files", SKIP[1], "native_remove_files:"))
        order.append(command)
        if "--upgrade-native-quick-menu" in command:
            order.extend((QUICK_BLOCK, QUICK_DONE))
        elif "--install-quick-menu" in command:
            order.append(QUICK_OPTION_DONE)
        if " install " in command:
            order.extend((*PREPARE, SHORTCUTS[0]))
        elif " check " in command:
            order.append(SKIP[0])
    order.extend((CLEANUP_REPORT, "native_uninstall_done:"))
    if any(lines.count(item) != 1 for item in order) or sorted(order, key=lines.index) != order:
        raise ValueError("Expected guarded deployment, verified shortcuts and uninstall fallback")
    upgrade = lines.index(QUICK_GATE[0])
    end = lines.index(QUICK_DONE)
    if (tuple(lines[upgrade:upgrade + 2]) != QUICK_GATE
            or "--upgrade-native-quick-menu" not in lines[upgrade + 2]
            or lines[upgrade + 3] != "Pop $0"
            or not any(line.startswith("StrCpy $NativeIntegrationIssues ")
                       for line in lines[lines.index(QUICK_BLOCK) + 1:end])
            or [line for line in lines if "$NativeOld" in line] != [*QUICK_READS, *QUICK_GATE]
            or [line for line in lines if "$NativeQuickBlocked" in line] != [QUICK_BLOCK, QUICK_SKIP]
            or "--install-quick-menu" not in lines[lines.index(QUICK_SKIP) + 1]):
        raise ValueError("Native legacy menu repair requires the exact previous version and directory")
    if any(line.lower().startswith(("setoutpath ", "file ", "writeuninstaller "))
           for line in lines[lines.index(OUTPUT) + 1:lines.index(UNINSTALL_SECTION)]):
        raise ValueError("Unexpected extraction after deployment")
    start = lines.index(REPORT)
    report = lines[start:lines.index("SectionEnd", start, lines.index(UNINSTALL_SECTION))]
    # /SAFEPPO resolves NSIS carriage returns and line feeds inside a
    # quoted argument. Keep the variable inside this exact MessageBox.
    warning = re.search(r'^MessageBox MB_ICONEXCLAMATION "[^"]*\$NativeIntegrationIssues" /SD IDOK$',
                        "\n".join(report), re.MULTILINE)
    if (not all(any(line.startswith("StrCpy " + variable + " ") for line in report)
                for variable in ("$NativeFinishTitle", "$NativeFinishText"))
            or not warning
            or any(line.split()[0].casefold() in ("abort", "quit") for line in report)
            or [line for line in report if line.lower().startswith("seterrorlevel ")] != [PARTIAL]):
        raise ValueError("Setup must report skipped integrations without undoing deployment")
    # An unverified executable must not run an integration command. Both
    # that skip and a failed optional cleanup use the same warning status,
    # but only after the deployed files have been removed successfully.
    skip = lines.index(SKIP[1])
    report = lines.index(CLEANUP_REPORT)
    log = lines.index("Function un.LogIssue")
    end = lines.index("native_uninstall_done:")
    if (lines.count(CLEANUP_FLAG) != 1 or lines[log + 1] != CLEANUP_FLAG
            or lines[skip - 1] != "Goto native_remove_files"
            or not lines[skip + 1].startswith('Push "[optional-cleanup] ')
            or lines[skip + 2:skip + 4] != ["Call un.LogIssue", "native_remove_files:"]
            or lines.count(PARTIAL) != 2 or lines[report + 1] != PARTIAL
            or not any(line.startswith("MessageBox MB_ICONEXCLAMATION ") for line in lines[report:end])
            or any(line.split()[0].casefold() in ("abort", "quit") for line in lines[report:end])):
        raise ValueError("Uninstall must report skipped or failed optional cleanup")
    return ["install", *INSTALL, "check", *UNINSTALL, "remove"]


def compiler(value):
    path = Path(value)
    if path.is_dir():
        path = path / "makensis.exe"
    resolved = Path(shutil.which(str(path)) or path).resolve(strict=True)
    expected = checked_version(resolved)
    version = subprocess.check_output([resolved, "/VERSION"], timeout=10).decode("ascii").strip()
    if version != expected:
        raise ValueError(f"NSIS compiler reported {version!r}, expected {expected}")
    return resolved, version


def manifests(stage, files):
    """Extract only the enumerated members into the installer's own temp area."""
    if not set(IMAGES) <= set(files):
        raise ValueError("Missing required desktop, CLI or worker image")
    package_images(files)
    if len(files) != len({name.casefold() for name in files}):
        raise ValueError("Duplicate package path on Windows")
    install = ["; Generated from the verified native portable files."]
    current = None
    lines = []
    for name in sorted(files):
        path = PurePosixPath(name)
        if (not path.parts or path.as_posix() != name or path.is_absolute()
                or ".." in path.parts or any(c in name for c in '\r\n"$:|*?\\<>')
                or any(p.endswith((" ", ".")) for p in path.parts)):
            raise ValueError(f"Unsafe installer member {name!r}")
        if (not re.fullmatch("[0-9a-f]{64}", files[name])
                or name.casefold() in ("uninstall.exe", ".qing-zip.pending")):
            raise ValueError(f"Bad package member or digest {name!r}")
        lines.append(f"{files[name]}  {name}\n")
        win = name.replace("/", "\\")
        folder = "\\".join(path.parts[:-1])
        if folder != current:
            current = folder
            suffix = "\\" + folder if folder else ""
            install.append(f'SetOutPath "$PLUGINSDIR\\payload{suffix}"')
        install.append('File "${STAGING}\\' + win + '"')
    install.append('SetOutPath "$PLUGINSDIR"')
    file = stage.with_name(stage.name + ".install-files.nsh")
    with file.open("x", encoding="utf-8-sig") as out:
        out.write("\n".join(install) + "\n")
    return file, "".join(lines)


def deploy_graph(packages, cargo="cargo", offline=True):
    """Refuse a new installer dependency or a source differing from the licensed graph."""
    approved = set()
    for relative in MANIFESTS:
        lock = ROOT / Path(relative).with_name("Cargo.lock")
        for item in tomllib.loads(lock.read_text(encoding="utf-8"))["package"]:
            key = item["name"], item["version"]
            if key in packages and "checksum" in item:
                approved.add((*key, item["source"], item["checksum"]))
    lock = tomllib.loads((DEPLOY / "Cargo.lock").read_text(encoding="utf-8"))["package"]
    actual = {(x["name"], x["version"]): (x.get("source"), x.get("checksum")) for x in lock}
    args = [cargo, "tree", "--locked", "--manifest-path", DEPLOY / "Cargo.toml", "--target", TARGET,
            "--prefix", "none", "--edges", "normal,build", "--format", "{p}"]
    if offline:
        args.append("--offline")
    graph = set()
    for line in subprocess.check_output(args, cwd=ROOT, encoding="utf-8").splitlines():
        match = re.fullmatch(r"(\S+) v(\S+)(?: .*)?", line)
        if not match:
            raise ValueError(f"Unexpected installer dependency line {line!r}")
        key = match.groups()
        if key[0] == "qing-deploy":
            continue
        if (*key, *actual[key]) not in approved:
            raise ValueError(f"Unreviewed install helper dependency {key!r}")
        graph.add(" ".join(key))
    if not graph:
        raise ValueError("Missing installer dependencies")
    return sorted(graph)


def build_deploy(lines, version, work, cargo, offline, packages):
    check_hardening()
    graph = deploy_graph(packages, cargo, offline)
    args = [cargo, "--config", "native/release.toml", "build", "--manifest-path",
            DEPLOY / "Cargo.toml", "--locked", "--release", "--target", TARGET,
            "--target-dir", work]
    if offline:
        args.append("--offline")
    env = {**distribution_env(), "QING_INSTALL_FILES": lines, "QING_INSTALL_VERSION": version}
    subprocess.run(args, env=env, cwd=ROOT, check=True, timeout=300)
    image = work / TARGET / "release/qing-deploy.exe"
    check_build_paths(image)
    info = inspect(image)
    issues = hardened_issues(info, expected_machine="0x8664")
    modules = imports(image)
    issues.extend(dll for dll in modules if needs_private_runtime(dll) or dll in BANNED_DLLS)
    if issues:
        raise ValueError(f"Installer helper failed PE audit: {issues}")
    return image, {**info, "path": GUARD, "sha256": sha(image), "imports": modules, "packages": graph}


def compile_installer(nsis, stage, files, icon, version, output, *,
                      packages=None, cargo="cargo", offline=True):
    if output.exists():
        raise FileExistsError(output)
    for path in (stage, icon, output):
        if not path.is_absolute() or any(c in str(path) for c in '"$\r\n'):
            raise ValueError(f"Unsupported NSIS path {path}")
    if packages is None:
        packages = dependency_graph(cargo, offline=offline)
    reviewed_menu_defaults((ROOT / "scripts/installer.nsi").read_text("utf-8-sig"))
    args = [nsis, "/NOCONFIG", "/WX", "/V2", "/INPUTCHARSET", "UTF8",
            "/DNATIVE_GPUI=1", f"/DVERSION={version}",
            f"/DNATIVE_FILE_VERSION={numeric_version(version)}", f"/DNATIVE_ICON={icon}",
            f"/DSTAGING={stage}", f"/DOUTPUT={output}", str(ROOT / "scripts/installer.nsi")]
    include, lines = manifests(stage, files)
    try:
        with tempfile.TemporaryDirectory(prefix="qing-deploy-build-") as temp:
            image, audit = build_deploy(lines, version, Path(temp), cargo, offline, packages)
            args.insert(-1, f"/DNATIVE_DEPLOY={image}")
            audit["nsis_version"] = checked_version(nsis)
            expanded = subprocess.check_output(
                [nsis, "/SAFEPPO", "/OUTPUTCHARSET", "UTF8", *args[1:]],
                cwd=ROOT / "scripts", timeout=60)
            audit["nsis_actions"] = reviewed_actions(expanded.decode("utf-8-sig"))
            subprocess.run(args, cwd=ROOT / "scripts", check=True, timeout=600)
    finally:
        include.unlink()
    if not output.is_file():
        raise ValueError("NSIS did not produce a setup image")
    return audit


def unpack(path, target):
    """Use the verified bundled 7-Zip reader. No installer verb or registry writes."""
    x64_runtime_files(ROOT)
    seven = ROOT / "runtime/7zip/7z.exe"
    work = target.parent
    env = {**os.environ, **{k: str(work) for k in ("APPDATA", "LOCALAPPDATA", "TEMP", "TMP")}}
    subprocess.run([seven, "x", "-y", "-bso0", "-bsp0", f"-o{target}", "--", path],
                   cwd=work, env=env, stdin=subprocess.DEVNULL, check=True, timeout=180,
                   creationflags=subprocess.CREATE_NO_WINDOW)
    return {p.relative_to(target).as_posix(): sha(p)
            for p in target.rglob("*") if p.is_file()}


def extract_legacy(directory, work):
    """Verify the two official inputs and return their shared installation catalog."""
    work.mkdir()
    files = {}
    for line in (DEPLOY / "legacy-0.18.0.sha256").read_text("utf-8").splitlines():
        digest, name = line.split("  ", 1)
        if name in files:
            raise ValueError("Duplicate legacy path")
        files[name] = digest
    for suffix, expected in (("setup.exe", OLD_SETUP), ("portable.zip", OLD_PORTABLE)):
        path = directory.resolve(strict=True) / ("qing-zip-0.18.0-" + suffix)
        if (sha(path) != expected or
                path.with_name(path.name + ".sha256").read_text().split() != [expected, path.name]):
            raise ValueError(f"Unexpected 0.18.0 input: {path.name}")
        actual = unpack(path, work / ("installed" if suffix == "setup.exe" else "portable"))
        if suffix == "setup.exe":
            if set(actual) - set(files) != PLUGINS:
                raise ValueError("Unexpected legacy installer extras")
            actual = {n: h for n, h in actual.items() if n not in PLUGINS}
            target = files
        else:
            target = {n: h for n, h in files.items() if n != "Uninstall.exe"}
        if actual != target:
            raise ValueError("Legacy 0.18.0 member or byte mismatch")
    return files


def verify_legacy(directory):
    with tempfile.TemporaryDirectory(prefix="qing-nsis-legacy-check-") as temp:
        return len(extract_legacy(directory, Path(temp).resolve() / "legacy"))


def bootstrap_info(setup, extracted, uninstaller):
    """Audit the NSIS stub, uninstaller and matched plugins separately from x64 payloads."""
    result = {}
    for name, path in [("Setup.exe", setup), ("Uninstall.exe", uninstaller),
                       *((n, extracted / n) for n in sorted(PLUGINS) if n.endswith(".dll"))]:
        modules = imports(path)
        machine = inspect(path)["machine"]
        if (machine not in ("0x014c", "0x8664") or BANNED_DLLS.intersection(modules)
                or any(needs_private_runtime(m) for m in modules)):
            raise ValueError(f"Unexpected NSIS PE type or runtime: {name}")
        result[name] = dict(machine=machine, imports=modules, sha256=sha(path))
    if len({v["machine"] for v in result.values()}) != 1:
        raise ValueError("Mixed NSIS bootstrap and plugin architectures")
    return result


def extract_setup(setup, files, guard, extracted):
    """Require the exact reviewed helper, plugins and portable files before reuse."""
    contents = unpack(setup, extracted)
    actual = {name.removeprefix(PAYLOAD): digest for name, digest in contents.items()}
    if len(contents) != len(actual) or any(n not in (PLUGINS | {GUARD}) and
                                          not n.startswith(PAYLOAD) for n in contents):
        raise ValueError(f"Unexpected extraction locations {sorted(contents)[:10]}")
    extra, missing = actual.keys() - files.keys(), files.keys() - actual.keys()
    mismatch = {name for name in files.keys() & actual.keys() if actual[name] != files[name]}
    if missing or mismatch:
        raise ValueError(f"Incomplete NSIS payload: missing {sorted(missing)[:5]}, "
                         f"changed {sorted(mismatch)[:5]}, extras {sorted(extra)[:10]}")
    allowed = PLUGINS | {"Uninstall.exe", GUARD}
    if extra != allowed:
        raise ValueError(f"Unexpected NSIS extras: {sorted(extra)}")
    if actual[GUARD] != guard["sha256"]:
        raise ValueError("Unexpected deployment helper")
    check_embedded(actual, guard["nsis_version"])
    return actual, extra


def inspect_installer(setup, files, guard, *, icon, audit=None):
    with tempfile.TemporaryDirectory(prefix="qing-native-nsis-") as temp:
        work = Path(temp).resolve()
        extracted = work / "unpacked"
        actual, extra = extract_setup(setup, files, guard, extracted)
        uninstaller = extracted / PAYLOAD / "Uninstall.exe"
        icon_hashes = verify_icons(icon_images(icon), setup, uninstaller)
        bootstrap = bootstrap_info(setup, extracted, uninstaller)
        nested = unpack(uninstaller, work / "uninstaller")
        if nested != {n: actual[n] for n in PLUGINS | {GUARD}}:
            raise ValueError(f"Unexpected Uninstall contents {sorted(nested)}")
        if audit is not None:
            audit["bootstrap"] = bootstrap
            audit["icon_png_sha256"] = icon_hashes
        return {name: actual[name] for name in sorted(extra)}
