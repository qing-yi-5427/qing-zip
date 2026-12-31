"""Make sure the reviewed destination and the actual output are the same directory."""
from browser import hashes, zip_file
from creation_controls import seed
from workbench import Access, TEXT, launch, main, require, same_tree, until


def fullwidth(exe, root, out, result):
    # Both are regular directories, with a distinct Windows spelling.
    folder = root/"报告\u3000"
    neighbour = root/"报告"
    folder.mkdir()
    neighbour.mkdir()
    payload = {"list.txt": TEXT, "card.bin": b"\x00\x01"}
    source = zip_file(folder, "archive.zip", payload)
    before = hashes([source])
    output = folder/source.stem
    other = neighbour/source.stem
    with launch(exe, [source], root/"profile", out, result) as w:
        w.wait_for("list.txt", Access.ENTRY)
        w.button("解压到", Access.BUTTON)
        expected = "预计位置  " + str(output)
        wrong = "预计位置  " + str(other)
        until(lambda: any(i.name in (expected, wrong) for i in w.ax.snapshot()),
              "Expected destination did not resolve")
        w.shot("01-projected")
        require(any(i.name == expected for i in w.ax.snapshot()),
                "The displayed destination lost the full-width space")
        w.button("上一级", Access.BUTTON)
        w.wait_for("预计位置  " + str(root/source.stem))
        w.button("原包目录", Access.BUTTON)
        w.wait_for(expected)
        w.button("解压", Access.BUTTON)
        until(lambda: same_tree(output, payload), "Destination changed after review")
        w.shot("02-finished")
    same_tree(output, payload)
    require(not list(neighbour.iterdir()) and not (root/source.stem).exists(),
            "Output leaked to another location")
    require(hashes([source]) == before, "Archive changed")
    result.update(projected=True, exact_target=True, neighbour_untouched=True, source_preserved=True)


def wrapped(exe, root, out, result):
    # A visual break in the estimate must never enter the control's accessible
    # name, a directory shortcut, or the output handed to the worker.
    profile = root / "profile"
    seed(profile, sameFolder=True, openAfter=False, closeAfter=False, reduceMotion=True)
    top = root / "项目归档 2026（研发与设计资料汇总）" / "华东区域工作组会议纪要（十二月）"
    top.mkdir(parents=True)
    payload = {"list.txt": TEXT, "card.bin": b"\x04\x01"}
    source = zip_file(top, "年度档案与会议纪要 2026.zip", payload)
    before = hashes([source])
    output = top / source.stem
    expected = "预计位置  " + str(output)

    def preview_span(w):
        # Measure the bands above and below the preview. Centering the sheet
        # or scrolling it moves both by the same amount.
        top_y = w.wait_for("上一级", Access.BUTTON).rect[3]
        bottom_y = w.wait_for("复制预计路径", Access.BUTTON).rect[1]
        return (bottom_y - top_y) / w.input.scale

    with launch(exe, [source], profile, out, result) as w:
        w.wait_for("list.txt", Access.ENTRY)
        w.button("解压到", Access.BUTTON)
        w.wait_for(expected)
        w.shot("01-long-destination")
        tall = preview_span(w)
        w.button("上一级", Access.BUTTON)
        w.wait_for("预计位置  " + str(top.parent / source.stem))
        w.shot("02-parent")
        w.button("上一级", Access.BUTTON)
        w.wait_for("预计位置  " + str(root / source.stem))
        until(lambda: tall - preview_span(w) >= 16, "The long path did not gain a line")
        short = preview_span(w)
        w.shot("03-shorter")
        w.button("原包目录", Access.BUTTON)
        w.wait_for(expected)
        until(lambda: abs(preview_span(w) - tall) <= 1, "The restored preview reflowed")
        w.shot("04-restored")
        w.button("解压", Access.BUTTON)
        until(lambda: same_tree(output, payload), "Wrapped target did not match the estimate")
        w.shot("05-result")
    require(same_tree(output, payload) and hashes([source]) == before,
            "The output or the original changed")
    require(set(root.iterdir()) == {profile, top.parent}
            and set(top.parent.iterdir()) == {top} and set(top.iterdir()) == {source, output},
            "Unexpected output after changing the parent folder")
    result.update(source_preserved=True, projected=expected, verified_files=len(payload),
                  preview_span_dip=[tall, short])


if __name__ == "__main__":
    raise SystemExit(main({"fullwidth": fullwidth, "wrapped": wrapped}))
