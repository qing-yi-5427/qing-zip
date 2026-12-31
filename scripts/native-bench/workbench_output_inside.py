"""Reject output inside an input folder and correct it without losing the draft."""
from creation_controls import complete
from host import digest
from workbench import Access, TEXT, launch, main, require, same_archive, until
from workbench_output import edit


def inside(exe, root, out, result):
    folder = root / "bundle"
    sub = folder / "inside"
    sub.mkdir(parents=True)
    source = sub / "draft.txt"
    with source.open("xb") as f:
        f.write(TEXT)
    stamp = source.stat().st_mtime_ns
    forbidden = sub / "blocked.zip"
    target = root / "outside.zip"
    profile = root / "profile"
    require(str(root).isascii(), "Choose an ASCII path for the private runner")

    def unchanged(expected):
        require(set(root.iterdir()) == expected and set(folder.iterdir()) == {sub}
                and set(sub.iterdir()) == {source}, "Unexpected file or directory left behind")
        require(source.stat().st_mtime_ns == stamp and source.read_bytes() == TEXT,
                "Input changed")

    with launch(exe, ["--compress-folder", folder], profile, out, result) as w:
        edit(w, "文件名", str(forbidden), folder.name + ".zip")
        w.button("开始压缩", Access.BUTTON)
        reason = "保存位置在来源文件夹内，压缩包会把自己打包进去"
        until(lambda: any(reason in (node.name or "") for node in w.ax.snapshot()),
              "No refusal of an archive inside its own input")
        w.wait_for("开始压缩", Access.BUTTON)
        unchanged({folder, profile})
        w.shot("01-refused")
        # Splitting an absolute path leaves only the basename in the name field.
        edit(w, "文件名", str(target), forbidden.name)
        complete(w)
        w.shot("02-created")
    unchanged({folder, profile, target})
    member = source.relative_to(root).as_posix()
    same_archive(target, {member: TEXT})
    result.update(refused=True, corrected=True, member=member, source_sha256=digest(source),
                  archive_sha256=digest(target))


if __name__ == "__main__":
    raise SystemExit(main({"inside": inside}))
