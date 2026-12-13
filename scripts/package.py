"""Stage explicitly selected, hardened executables and allowlisted resources."""
import argparse
import json
import shutil
import zipfile
from pathlib import Path

from audit_pe_security import hardened_issues, imports, inspect, needs_private_runtime
from x64_runtime import x64_runtime_files
from slim_python_runtime import stage_python_runtime
from slim_resources import NON_NOTICE_TREES, ZPAQ_SOURCE_FILES, stage_resources


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--binary-directory", required=True, type=Path,
                        help="Exact release directory returned by build-hardened.ps1")
    parser.add_argument("--check-inputs", action="store_true",
                        help="Validate inputs without creating or changing package artifacts")
    parser.add_argument("--output-directory", type=Path,
                        help="Fresh output directory; defaults to the project's dist directory")
    parser.add_argument("--architecture", choices=["x64","arm64"], default="x64")
    parser.add_argument("--runtime-directory", type=Path, help="Verified ARM64 runtime staging directory")
    args = parser.parse_args()
    if (args.architecture == "arm64") != (args.runtime_directory is not None):
        parser.error("ARM64 requires its own runtime directory; x64 always uses its shipped runtime")
    root = Path(__file__).resolve().parents[1]
    binaries = args.binary_directory.resolve(strict=True)
    if not binaries.is_dir():
        raise SystemExit(f"Not a binary directory: {binaries}")
    sources = [(binaries / "obz-gui.exe", "qing-zip.exe"),
               (binaries / "obz.exe", "obz.exe"),
               (binaries / "obz-worker.exe", "obz-worker.exe"),
               (root / "README.md", "README.md"),
               (root / "CONTRIBUTING.md", "CONTRIBUTING.md"),
               (root / "SECURITY.md", "SECURITY.md"),
               (root / "LICENSE", "LICENSE"),
               (root / "docs/deep-extraction.md", "docs/deep-extraction.md"),
               (root / "docs/archive-recovery.md", "docs/archive-recovery.md")]
    if args.architecture == "x64":
        sources.insert(3, (binaries / "qing_zip_app.dll", "qing_zip_app.dll"))
    for source, _ in sources:
        if not source.is_file():
            raise SystemExit(f"Missing package input: {source}")
    # Recheck the exact binaries even for direct invocations. There is no
    # fallback to the old ordinary target/release output directory.
    for source, _ in sources:
        if source.suffix.lower() not in (".dll", ".exe"):
            continue
        problems = hardened_issues(inspect(source), expected_machine="0xaa64" if args.architecture == "arm64" else "0x8664")
        # No private CRT or WebView loader is shipped beside the authored
        # executables. Detect accidental links on build machines that have them.
        problems.extend(f"unbundled import {dll}" for dll in imports(source) if needs_private_runtime(dll))
        if problems:
            raise SystemExit(f"PE mitigation gate failed: {source}: {', '.join(problems)}")
    for name in ("runtime", "licenses", "assets"):
        if not (root / name).is_dir():
            raise SystemExit(f"Missing package directory: {root / name}")
    runtime_source = root / "runtime"
    if args.architecture == "arm64":
        from arm64_package_runtime import verify_layout
        runtime_source = args.runtime_directory.resolve(strict=True)
        verify_layout(runtime_source)
    else:
        try:
            x64_files = x64_runtime_files(root)
        except (KeyError, OSError, ValueError) as error:
            raise SystemExit(str(error)) from error
    if args.check_inputs:
        print(f"Package inputs verified: {binaries}")
        return

    version = json.loads((root / "obz-gui/tauri.conf.json").read_text(encoding="utf-8"))["version"]
    output_directory = args.output_directory.resolve() if args.output_directory else root / "dist"
    if output_directory.is_relative_to(runtime_source) or any(output_directory.is_relative_to(root / name) for name in ("runtime", "licenses", "assets")):
        raise SystemExit("Package output must be outside copied resource directories")
    suffix = "-arm64" if args.architecture == "arm64" else ""
    stage = output_directory / f"qing-zip-{version}{suffix}-portable"
    archive = output_directory / f"qing-zip-{version}{suffix}-portable.zip"
    uninstall_manifest = stage.with_name(f"{stage.name}.uninstall-files.nsh")
    for output in (stage, archive, uninstall_manifest):
        if output.exists():
            raise SystemExit(f"Package output already exists; use a fresh dist directory: {output}")
    stage.mkdir(parents=True)
    for source, destination in sources:
        target = stage / destination
        target.parent.mkdir(parents=True, exist_ok=True)
        shutil.copy2(source, target)
    def ignore_resources(directory, names):
        ignored = set(shutil.ignore_patterns("__pycache__", "*.pyc", "generate.py")(directory, names))
        ignored.update(name for name in names
                       if (Path(directory) / name).relative_to(root).as_posix() in NON_NOTICE_TREES)
        return ignored
    if args.architecture == "arm64":
        shutil.copytree(runtime_source, stage / "runtime")
        for name in ("licenses", "assets"):
            shutil.copytree(root / name, stage / name, ignore=ignore_resources)
    else:
        for relative in x64_files:
            if relative.parts[0] == "python" or relative in ZPAQ_SOURCE_FILES:
                continue
            target = stage / "runtime" / relative
            target.parent.mkdir(parents=True, exist_ok=True)
            shutil.copy2(runtime_source / relative, target)
        stage_python_runtime(runtime_source / "python", stage / "runtime/python")
        stage_resources(root, stage)
    # This dependency has a local owned-output extension. Ship the original
    # license and modification provenance without touching generated user notices.
    modified_crate = root / "obz-rs/vendor/lzma-rust2"
    modified_notice = stage / "licenses/lzma-rust2-modified-0.23.0"
    modified_notice.mkdir()
    for name in ("LICENSE", "README.md", "QING-ZIP-MODIFICATIONS.md", "UPSTREAM.json"):
        shutil.copyfile(modified_crate / name, modified_notice / name)
    with (stage / "licenses/THIRD-PARTY-NOTICES.txt").open("a", encoding="utf-8") as notice_file:
        notice_file.write("\nModified lzma-rust2 0.23.0: see licenses/lzma-rust2-modified-0.23.0/. Full source is in the engine-sources release asset and obz-rs/vendor/lzma-rust2.\n")
    if args.architecture == "arm64":
        # The common notice tree ships x64 build descriptions. Keep the legal
        # texts, and replace just the architecture-specific build records.
        shutil.copyfile(runtime_source / "zpaq/SOURCE.json", stage / "licenses/zpaq-7.15/SOURCE.json")
        seven_notes = stage / "licenses/7zip-26.06/README.txt"
        seven_notes.write_text("7-Zip 26.06 for Windows ARM64\n"
            "7z.exe and 7z.dll are the official ARM64 binaries; 7z.sfx is built from the official SFXWin source.\n"
            "See License.txt and runtime/7zip/provenance.json for licenses, exact sources, hashes and build command.\n",
            encoding="utf-8")
        with (stage / "licenses/THIRD-PARTY-NOTICES.txt").open("a",encoding="utf-8") as notice_file:
            notice_file.write("\nNSIS 3.13 installer and uninstaller (x86): see runtime/NSIS-COPYING.txt.\n")
        readme = stage / "README.md"
        notice = ("# qing-zip Windows ARM64\n\nWindows 11 ARM64 试用版。桌面程序、CLI、NanaZip、7-Zip、"
                  "自解压模板、Python 和 ZPAQ 均为原生 ARM64。安装和卸载界面使用 Windows 的 x86 兼容层。"
                  "桌面界面需要系统的 Edge WebView2 运行时。便携版解压后直接启动 qing-zip.exe。\n\n")
        readme.write_text(notice + readme.read_text(encoding="utf-8"), encoding="utf-8")
    files = sorted(p for p in stage.rglob("*") if p.is_file())
    lines = ["; Generated by package.py from the actual shipped file list."]
    for path in files:
        name = str(path.relative_to(stage)).replace("$", "$$").replace('"', '$\\"')
        lines.append('!insertmacro RemoveShippedFile "' + name + '"')
    for path in sorted((p for p in stage.rglob("*") if p.is_dir()),
                       key=lambda p: len(p.parts), reverse=True):
        lines.append('RMDir "$INSTDIR\\' + str(path.relative_to(stage)).replace("$", "$$") + '"')
    uninstall_manifest.write_text("\n".join(lines) + "\n", encoding="utf-8")
    with zipfile.ZipFile(archive, "w", zipfile.ZIP_DEFLATED, compresslevel=6) as output:
        for path in files:
            output.write(path, path.relative_to(stage).as_posix())
    with zipfile.ZipFile(archive) as output:
        if output.testzip() is not None:
            raise SystemExit("Portable archive integrity check failed")
    print(archive)


if __name__ == "__main__":
    main()
