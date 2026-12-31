"""Check native parity *scope* against immutable source, never infer a pass.

Read the original tree directly from Git. No checkout or WebView runtime is
required. Run from any directory in the rewrite checkout.
"""
from __future__ import annotations

import argparse
import io
import json
from pathlib import Path
import re
import subprocess
import zipfile


BASE = "e3aa609c779e430669dd184e6134704f172bc8ba"
ROOT = Path(__file__).resolve().parents[2]
PARITY = ROOT / "docs/native/parity.md"
SCOPES = ("obz-rs/src", "obz-rs/tests", "obz-gui/src", "obz-gui/frontend",
          "obz-gui/tests", "scripts", ".github/workflows", "qing-shell")


def sources():
    payload = subprocess.check_output(
        ["git", "archive", "--format=zip", BASE, *SCOPES], cwd=ROOT)
    with zipfile.ZipFile(io.BytesIO(payload)) as archive:
        # Git for Windows may materialize CRLF in a text archive. The baseline
        # line anchors and source line numbers should not depend on checkout settings.
        return {name: archive.read(name).decode("utf-8-sig").replace("\r\n", "\n")
                for name in archive.namelist()
                if name.endswith((".rs", ".js", ".cjs", ".html", ".yml", ".py",
                                  ".ps1", ".css", ".nsi", ".cpp", ".h", ".def"))}


def inventory(tree):
    def within(prefix, suffix):
        return {path[len(prefix) + 1:]: src for path, src in tree.items()
                if path.startswith(prefix + "/") and path.endswith(suffix)}

    js = within("obz-gui/frontend", ".js")
    html = within("obz-gui/frontend", ".html")
    linked = set(re.findall(r'<script src="([^"]+)"', "\n".join(html.values())))
    app = tree["obz-gui/src/app.rs"]
    handlers = app.split("tauri::generate_handler![", 1)[1].split("]", 1)[0]
    commands = {}
    for token in handlers.split(","):
        name = token.strip()
        leaf = name.split("::")[-1]
        matches = [f"{file}:{n}" for file, code in js.items()
                   for n, line in enumerate(code.splitlines(), 1)
                   if re.search(r"""['"]""" + re.escape(leaf) + r"""['"]""", line)]
        commands[name] = matches
    options = sorted(set(re.findall(r"""['"](qing-[a-z-]+)['"]""",
                                    "\n".join(js.values()))) - {"qing-archive", "qing-zip"})
    formats = re.findall(r"\['([^']+)',", re.search(
        r"^const formats=(.*);$", js["app.js"], re.MULTILINE).group(1))
    tests = {}
    for directory in ("obz-rs/src", "obz-rs/tests", "obz-gui/src", "obz-gui/tests"):
        tests[directory] = {name: code.count("#[test]")
                            for name, code in within(directory, ".rs").items()}
    return dict(base=BASE, commands=commands,
                entries={k: sorted(re.findall(r'<script src="([^"]+)"', v))
                         for k, v in html.items()},
                unreferenced_scripts=sorted(set(js) - linked),
                frontend=sorted(js), preferences=options, create_formats=formats,
                tests=tests, cjs=sorted(within("obz-gui/tests", ".cjs")),
                shell_tests=sorted(within("qing-shell/tests", ".cpp")),
                automation=sorted(within(".github/workflows", ".yml")),
                python=sorted(within("scripts", ".py")),
                powershell=sorted(within("scripts", ".ps1")))


def check_doc(doc, data):
    """Reject omissions and duplicate ownership, not judge native behavior."""
    lines = doc.splitlines()
    start = lines.index("<!-- command-map -->")
    stop = lines.index("<!-- /command-map -->")
    mapped = []
    failures = []
    ids = []
    for line in lines[:start] + lines[stop + 1:]:
        if not (match := re.match(r"^\| ([A-Z]+\d{2}) \|", line)):
            continue
        ids.append(match[1])
        mark = line.split("|")[-2].strip()
        if mark not in ("NOT RUN", "BLOCKED", "PARTIAL", "FAIL", "SKIP") and not (
                mark.startswith("PASS ") and len(mark) >= 12):
            failures.append(f"Missing status or receipt reference in {match[1]}")
    if not ids or len(ids) != len(set(ids)):
        failures.append("Missing or duplicate case IDs")
    for line in lines[start:stop]:
        if not (match := re.match(r"^\| ([A-Z]+\d{2}(?:、[A-Z]+\d{2})*) \|", line)):
            continue
        for case in match[1].split("、"):
            if case not in ids:
                failures.append("Unknown scenario " + case)
        mapped.extend(re.findall(r"([a-z][a-z0-9_]+)", line.split("|")[2]))
    commands = [item.split("::")[-1] for item in data["commands"]]
    for name in sorted(set(commands + mapped)):
        if commands.count(name) != 1 or mapped.count(name) != 1:
            failures.append(f"Command {name} has {mapped.count(name)} mappings")
    for term in (data["frontend"] + data["preferences"] + data["shell_tests"]
                 + data["cjs"] + list(data["tests"]["obz-rs/tests"])):
        if not re.search(r"(?<![A-Za-z0-9_-])" + re.escape(term) + r"(?![A-Za-z0-9_-])", doc):
            failures.append(f"Unreferenced source or setting {term}")
    format_case = next((line for line in lines if line.startswith("| C03 |")), "")
    for fmt in data["create_formats"]:
        if f"`{fmt}`" not in format_case:
            failures.append(f"Unreferenced create format {fmt}")
    if data["base"] not in doc:
        failures.append("Missing baseline commit")
    if failures:
        raise ValueError("\n".join(failures))
    return len(ids)


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--out", type=Path, help="New local JSON evidence file")
    parser.add_argument("--check", action="store_true", help="Validate parity.md inventory")
    args = parser.parse_args()
    data = inventory(sources())
    if args.out:
        args.out.parent.mkdir(parents=True, exist_ok=True)
        with args.out.open("x", encoding="utf-8") as stream:
            json.dump(data, stream, indent=2, ensure_ascii=False)
    print(f"Baseline {BASE}")
    print(f"Registered commands {len(data['commands'])}")
    print("No matching literal in JS", [k for k, v in data["commands"].items() if not v])
    for k in ("frontend", "preferences", "create_formats", "cjs", "shell_tests",
              "python", "powershell", "automation"):
        print(k, len(data[k]))
    print("Scripts missing from both HTML files", data["unreferenced_scripts"])
    for key, values in data["tests"].items():
        print(key, len(values), "Rust files,", sum(values.values()), "test attributes")
    if args.check:
        cases = check_doc(PARITY.read_text(encoding="utf-8"), data)
        print(f"Inventory only: {cases} scenario IDs. Native behavior still requires evidence.")


if __name__ == "__main__":
    main()
