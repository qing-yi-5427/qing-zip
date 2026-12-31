"""Prove that isolated Explorer commands do not construct workspace controls."""
from contextlib import contextmanager
import json
import zipfile

from creation_controls import complete
from creation_reader import exact_output
from host import digest, private_app
from workbench import Access, TEXT, Window, archive, main, require, same_archive


@contextmanager
def traced(exe, args, root, out, result, *, workspace=False):
    record = {}
    result["runs"] = [record]
    profile = root/"profile"
    with private_app(exe, args, profile, record, extra_env={"QING_ZIP_LAUNCH_TIMES": "1"}) as app:
        w = Window(app, out, record)
        try:
            yield w
        except Exception:
            if app.alive():
                w.shot("failure")
                record["last_controls"] = [n.name for n in w.ax.snapshot()][:45]
            raise
    trace = profile/"temp"/f"launch-{record['pid']}.json"
    require(trace.is_file() and trace.resolve().is_relative_to(profile), "Missing private diagnostic")
    marks = dict(json.loads(trace.read_bytes())["marks_us"])
    require("view_built" in marks and "startup_drained" in marks, "Missed view initialization")
    require(("workbench_controls" in marks) == workspace and ("shell_ready" in marks) != workspace,
            "Wrong window path or missing setup stamp")
    result.update(kind="workbench" if workspace else "compact", marks_us=marks)


def workbench(exe, root, out, result):
    with traced(exe, [], root, out, result, workspace=True) as w:
        w.button("工具箱", Access.BUTTON)
        w.wait_for("搜索工具", Access.EDIT)
        w.shot("01-tools")


def pack(exe, root, out, result, *, group):
    path = root/"项目"
    path.mkdir()
    text = path/"本周.txt"
    text.write_bytes(TEXT)
    args = ["--compress-folder", path] if group else ["--compress-files", text]
    with traced(exe, args, root, out, result) as w:
        w.wait_for("开始压缩", Access.BUTTON)
        w.absent("最近打开")
        w.shot("01-plan")
        complete(w)
        w.wait_for("查看结果")
        w.shot("02-complete")
    output = exact_output(root if group else path, ".zip")
    expected = {f"{path.name}/{text.name}" if group else text.name: TEXT}
    same_archive(output, expected)
    require(text.read_bytes() == TEXT, "Input bytes changed")
    result.update(output_sha256=digest(output), verified=sorted(expected))


def files(exe, root, out, result):
    pack(exe, root, out, result, group=False)


def folder(exe, root, out, result):
    pack(exe, root, out, result, group=True)


def extract(exe, root, out, result, verb):
    sample = root/"汇总.zip"
    items = {"清单.txt": TEXT, "笔记.txt": b"todo"}
    if verb.startswith("--quick-extract"):
        contents = {"内层.zip": archive({"清单.txt": TEXT}), "笔记.txt": b"todo"}
    else:
        contents = items
    sample.write_bytes(archive(contents))
    before = digest(sample)
    with traced(exe, [verb, sample], root, out, result) as w:
        w.wait_for("查看结果")
        w.absent("最近打开")
        if verb == "--quick-extract-keep":
            w.wait_for("一键解压  ·  汇总.zip  ·  进度")
        destination = root if verb == "--extract-here" else root/sample.stem
        w.wait_for(str(destination))
        w.shot("01-result")
    require(digest(sample) == before, "Input archive changed")
    folder = root if verb == "--extract-here" else root/sample.stem
    outputs = [p for p in folder.rglob("*") if p.is_file() and p != sample and
               not p.is_relative_to(root/"profile")]
    require(len(outputs) == 2 and {p.name:p.read_bytes() for p in outputs} == items,
            "Unexpected extraction result")
    with zipfile.ZipFile(sample) as original:
        require(original.testzip() is None, "Input no longer passes CRC")
    result.update(verb=verb, verified=sorted(items), original_preserved=True)


def smart(exe, root, out, result):
    extract(exe, root, out, result, "--smart-extract")


def here(exe, root, out, result):
    extract(exe, root, out, result, "--extract-here")


def quick(exe, root, out, result):
    extract(exe, root, out, result, "--quick-extract-keep")


if __name__ == "__main__":
    raise SystemExit(main({fn.__name__: fn for fn in (workbench, files, folder, smart, here, quick)}))
