"""Create plan, review, interrupted source and retry through the native UI."""
from __future__ import annotations

from workbench import TEXT, launch, main, require, same_archive


def interrupted(exe, root, out, result, count=3):
    items = [root/f"分组-{n}.txt" for n in range(1, count + 1)]
    for i, item in enumerate(items):
        item.write_bytes(bytes([i])+TEXT)
    def outputs():
        return set(root.glob("*.zip"))
    first = items[0].with_name(items[0].name+".zip")
    with launch(exe, ["--compress-files", *items], root/"profile", out, result) as w:
        w.button("每个来源单独压缩")
        w.button("开始压缩")
        w.wait_for("按计划创建")
        w.shot("01-plan")
        require(not outputs(), "Review unexpectedly created output")
        held = root/"临时移开.txt"
        require(items[1].resolve().parent == root.resolve() == held.resolve().parent,
                "Fixture paths left disposable directory")
        items[1].rename(held)
        w.button("按计划创建")
        w.wait_for("调整并重试未创建的项目")
        w.shot("02-retained")
        require(outputs() == {first}, "Only the first archive should exist on interruption")
        same_archive(first, {items[0].name: items[0].read_bytes()})
        stamp = first.read_bytes(), first.stat().st_mtime_ns
        held.rename(items[1])
        w.button("调整并重试未创建的项目")
        w.wait_for("开始压缩")
        w.shot("03-restored")
        w.button("开始压缩")
        w.wait_for("按计划创建")
        require(outputs() == {first}, "A replayed source was written before review")
        w.shot("04-replan")
        w.button("按计划创建")
        w.wait_for("查看结果")
        w.shot("05-complete")
        require(stamp == (first.read_bytes(),first.stat().st_mtime_ns),
                "Previously verified output was touched")
        w.button("详情")
        w.wait_for("查看所选结果" if count > 2 else "重新检查")
        w.shot("06-report")
    require(outputs() == {item.with_name(item.name+".zip") for item in items}, "Wrong outputs")
    for i, item in enumerate(items):
        require(item.read_bytes() == bytes([i])+TEXT, "Input changed")
        same_archive(item.with_name(item.name+".zip"), {item.name:item.read_bytes()})
    result.update(created=count, retry=count - 1, first_output_unchanged=True, bytes_verified=True)


def remaining_one(exe, root, out, result):
    interrupted(exe, root, out, result, count=2)


if __name__ == "__main__":
    raise SystemExit(main({case.__name__: case for case in (interrupted, remaining_one)}))
