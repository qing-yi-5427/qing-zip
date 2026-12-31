"""Resize the actual Explorer progress view and account for every visible action."""
import win32con as wc
import win32gui

from creation_controls import complete, seed
from creation_reader import exact_output
from host import digest
from workbench import Access, TEXT, main, require, same_archive, until
from workbench_compact import traced


def client(w):
    return win32gui.GetClientRect(w.hwnd)[2:]


def resize(w, size):
    target = tuple(round(v*w.input.scale) for v in size)
    w.input.resize(*target)
    until(lambda: client(w) == target, f"Client did not reach {size}")
    return target


def bounds(w, target, path):
    width, height = target
    items = w.ax.snapshot()
    controls = ("详情", "查看结果", "关闭")
    rows = [item for item in items if item.name in controls and item.role == Access.BUTTON
            and item.rect[1] > 42*w.input.scale]
    if len(rows) != 3 or sorted(i.name for i in rows) != sorted(controls):
        return None
    note = [i for i in items if "已通过完整性检查" in i.name]
    names = [i for i in items if i.name == str(path)]
    if len(note) != 1 or len(names) != 1:
        return None
    for i in [*rows, *note, *names]:
        left, top, right, bottom = i.rect
        if not (0 <= left < right <= width and 0 < top < bottom <= height):
            return None
    detail, show, close = sorted(rows, key=lambda i: i.rect[0])
    if (detail.name, show.name, close.name) != controls:
        return None
    if not (names[0].rect[3] < note[0].rect[1] and note[0].rect[3] < detail.rect[1]
            and detail.rect[2] < show.rect[0] and show.rect[2] < close.rect[0]):
        return None
    gap = (detail.rect[1] - note[0].rect[3])/w.input.scale
    if gap > 105:
        return None
    return dict(client=target, positions={i.name: i.rect for i in rows},
                verified=note[0].name, path=names[0].name, gap_dip=round(gap, 2))


def check(exe, root, out, result, theme):
    seed(root/"profile", theme=theme, reduceMotion=True)
    source = root/("交付稿-"+"qing-zip演示"*6+"-确认.txt")
    source.write_bytes(TEXT)
    result.update(theme=theme, sizes=[])
    with traced(exe, ["--compress-files", source], root, out, result) as w:
        w.wait_for("开始压缩", Access.BUTTON)
        large = (740, 724)
        target = resize(w, large)
        until(lambda: w.ax.point("开始压缩", Access.BUTTON)[1] > 650, "No resized form")
        complete(w)
        w.wait_for("查看结果", Access.BUTTON)
        output = exact_output(root, ".zip")
        for index, size in enumerate([large, (480, 440), (526, 258), (480, 236)], 1):
            if index > 1:
                target = resize(w, size)
            until(lambda: bounds(w, target, output), "Clipped or detached task controls")
            w.shot(f"{index:02}-{size[0]}x{size[1]}")
            report = bounds(w, target, output)
            require(report and client(w) == target, "Progress view changed bounds")
            result["sizes"].append(report)
        w.button("详情", Access.BUTTON)
        w.wait_for("结果  " + str(output))
        w.key(wc.VK_ESCAPE)
        w.wait_for("查看结果", Access.BUTTON)
        w.shot("05-restored")
    same_archive(output, {source.name: TEXT})
    require(source.read_bytes() == TEXT, "Input changed")
    result["output_sha256"] = digest(output)


def light(exe, root, out, result):
    check(exe, root, out, result, "light")


def dark(exe, root, out, result):
    check(exe, root, out, result, "dark")


if __name__ == "__main__":
    raise SystemExit(main({"light": light, "dark": dark}))
