"""Never default a nested extraction to its private staging directory."""
from creation_controls import seed
from workbench import Access, TEXT, launch, main, require, same_tree, until
from workbench_output import edit
from workbench_sessions import assert_recent, layers, open_layers


LABEL = "预计位置  "


def nested(exe, root, out, result):
    profile = root/"profile"
    seed(profile, sameFolder=True, reduceMotion=True)
    sample, original = layers(root)
    with launch(exe, [sample], profile, out, result) as w:
        open_layers(w)
        w.absent("智能解压")
        w.button("解压到", Access.BUTTON)
        w.shot("01-inner")
        expected = root/"inner"
        w.wait_for(LABEL + str(expected))
        w.wait_for("外层目录", Access.BUTTON)
        edit(w, "保存到", str(root/"elsewhere"), str(root))
        w.wait_for(LABEL + str(root/"elsewhere"/"inner"))
        w.button("外层目录", Access.BUTTON)
        w.wait_for(LABEL + str(expected))
        w.shot("02-reset")
        w.button("解压", Access.BUTTON)
        until(lambda: same_tree(expected, {"old.txt": TEXT, "sibling.bin": b"unchanged"}),
              "Nested extraction did not use the visible parent")
        w.wait_for("old.txt", Access.ENTRY)
        w.shot("03-saved")
    same_tree(expected, {"old.txt": TEXT, "sibling.bin": b"unchanged"})
    require(not (root/"elsewhere").exists() and sample.read_bytes() == original,
            "Wrong destination or outer archive changed")
    assert_recent(profile, [sample])
    result.update(levels=2, outerUnchanged=True, privatePathAbsent=True)


if __name__ == "__main__":
    raise SystemExit(main({"nested": nested}))
