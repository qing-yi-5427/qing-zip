"""Immutable checkpoints for workbench runs using only new, ordinary files.

The plan is durable before the first launch. A completed case never depends on
an in-place rewrite of the previous case's evidence. A stopped run has no valid
final index and must not be reported as a fully tested suite.
"""
from __future__ import annotations

import hashlib
import json
import os
from pathlib import Path
import re


VERSION = 1


def _encode(record):
    return json.dumps(record, ensure_ascii=False, indent=2, allow_nan=False).encode("utf-8")


def _write(path: Path, record):
    data = _encode(record)
    with path.open("xb") as stream:
        stream.write(data)
        stream.flush()
        os.fsync(stream.fileno())
    return hashlib.sha256(data).hexdigest()


def save_image(path, image):
    with path.open("xb") as stream:
        image.save(stream, format="PNG")
        stream.flush()
        os.fsync(stream.fileno())


def _validate_cases(names):
    if (not names or any(not re.fullmatch(r"[\w-]+", name) for name in names)
            or len(set(n.casefold() for n in names)) != len(names)):
        raise ValueError("Missing, duplicate or unsafe workbench case name")


class Checkpoints:
    def __init__(self, folder: Path, report: dict, names):
        self.folder = folder
        self.names = list(names)
        _validate_cases(self.names)
        plan = {key: value for key, value in report.items() if key != "cases"}
        plan.update(cases=self.names, version=VERSION)
        self.identity = _write(folder / "plan.json", plan)
        self.cases = {}

    def save(self, name, result):
        if len(self.cases) >= len(self.names) or name != self.names[len(self.cases)]:
            raise ValueError("Unplanned or repeated workbench case")
        if result.get("status") not in {"passed", "failed"}:
            raise ValueError("Cannot checkpoint an unfinished workbench case")
        self.cases[name] = _write(self.folder / name / "case.json",
                                  dict(plan=self.identity, case=name, result=result))

    def finish(self, report):
        if list(self.cases) != self.names or list(report["cases"]) != self.names:
            raise ValueError("Incomplete workbench run")
        index = dict(version=VERSION, plan=self.identity, cases=self.cases)
        final = {**report, "checkpoints": index}
        verify(self.folder, final)
        _write(self.folder / "workbench.json", final)


def verify(folder: Path, data):
    """Check an entire run, preserving support for earlier signed-off inventories."""
    plan_path = folder / "plan.json"
    index = data.get("checkpoints")
    if index is None and not plan_path.exists():
        return
    if not isinstance(index, dict) or index.get("version") != VERSION:
        raise ValueError("Missing or unknown checkpoint format")
    names = list(data["cases"])
    _validate_cases(names)
    plan = {k: v for k, v in data.items() if k not in ("cases", "checkpoints")}
    plan.update(cases=names, version=VERSION)
    actual = plan_path.read_bytes()
    if (actual != _encode(plan) or hashlib.sha256(actual).hexdigest() != index.get("plan")
            or list(index.get("cases", {})) != names):
        raise ValueError("Workbench report differs from its planned cases or binary")
    for name in names:
        raw = (folder / name / "case.json").read_bytes()
        expected = dict(plan=index["plan"], case=name, result=data["cases"][name])
        if raw != _encode(expected) or hashlib.sha256(raw).hexdigest() != index["cases"][name]:
            raise ValueError(f"Workbench checkpoint changed for {name}")
