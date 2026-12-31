"""Archive names, directory changes and publication decisions on ordinary private files."""
from __future__ import annotations

import tarfile

import win32con as wc

from creation_controls import choose, click, complete, current, seed
from creation_reader import contents, hashed, seven_metadata
from host import digest
from workbench import Access, TEXT, launch, main, require, same_archive, until


def edit(w, field, text, previous):
    w.button(field, Access.EDIT)
    until(lambda: w.wait_for(field, Access.EDIT).focus, f"No focus for {field}")
    w.input.key(wc.VK_END)
    for _ in previous:
        w.input.key(wc.VK_BACK)
    w.input.text(text)
    w.key(wc.VK_END)


def compound(exe, root, out, result):
    source = root / "plan.data"
    source.write_bytes(TEXT)
    with launch(exe, ["--compress-files", source], root/"profile", out, result) as w:
        edit(w, "文件名", "Notes.2026.Tar.Gz", source.name+".zip")
        until(lambda: current(w, "格式") == "TGZ", "Wrong compound archive type")
        w.shot("01-typed")
        choose(w, "格式", "TXZ")
        w.shot("02-format")
        complete(w)
        w.shot("03-created")
    target = root/"Notes.2026.tar.xz"
    require({p for p in root.iterdir() if p.is_file()} == {source, target},
            "An alias or redundant suffix affected the destination")
    with tarfile.open(target, "r:xz") as archive:
        require(archive.getnames() == [source.name] and
                archive.extractfile(source.name).read() == TEXT == source.read_bytes(),
                "Unexpected TAR members")
    result.update(target=target.name, archive_sha256=digest(target), member_sha256=hashed(TEXT))


def full_path(exe, root, out, result):
    source = root / "draft.txt"
    source.write_bytes(TEXT)
    target = root/"shared files"/"Report.7Z"
    target.parent.mkdir()
    require(str(target).isascii(), "Use an ASCII path for the private input driver")
    with launch(exe, ["--compress-files", source], root/"profile", out, result) as w:
        edit(w, "文件名", f'"{target}"', source.name+".zip")
        until(lambda: current(w, "格式") == "7Z", "Pasted extension did not select 7Z")
        w.shot("01-path")
        complete(w)
        w.shot("02-created")
    require({p for p in root.iterdir() if p.is_file()} == {source} and
            list(target.parent.iterdir()) == [target], "Wrong destination folder")
    _, members = seven_metadata(exe, root, target)
    require([m["Path"] for m in members] == [source.name], "Wrong archive member")
    require(contents(exe, root, target) == TEXT == source.read_bytes(), "7z data mismatch")
    result.update(target=target.name, archive_sha256=digest(target), member_sha256=hashed(TEXT))


def invalid(exe, root, out, result):
    source = root/"report.txt"
    source.write_bytes(TEXT)
    previous = source.name+".zip"
    result["refused"] = []
    with launch(exe, ["--compress-files", source], root/"profile", out, result) as w:
        for i, bad in enumerate(("file?.zip", "archive. ", "test/not-a-folder.zip"), 1):
            edit(w, "文件名", bad, previous)
            w.button("开始压缩", Access.BUTTON)
            w.wait_for("压缩包文件名无效。" if i < 3 else "请填写完整的保存路径，或只输入文件名。")
            require(w.wait_for("文件名", Access.EDIT).focus, "Bad name lost keyboard focus")
            require({p.name for p in root.iterdir()} == {source.name, "profile"} and
                    source.read_bytes() == TEXT, "Invalid request wrote output")
            w.shot(f"0{i}-rejected")
            result["refused"].append(bad)
            previous = bad
        edit(w, "文件名", "final.v2", previous)
        complete(w)
        w.shot("04-corrected")
    same_archive(root/"final.v2.zip", {source.name: TEXT})
    require(source.read_bytes() == TEXT, "Invalid name changed input")
    result.update(corrected=True)


def collision(exe, root, out, result):
    source = root/"work.txt"
    source.write_bytes(TEXT)
    held = root/"work.txt.zip"
    held.write_bytes(b"preserve the existing document")
    stamp = digest(held), held.stat().st_mtime_ns
    candidate = root/"work.txt (2).zip"
    fresh = root/"work.txt (3).zip"
    with launch(exe, ["--compress-files", source], root/"profile", out, result) as w:
        w.button("开始压缩", Access.BUTTON)
        w.wait_for("按计划创建", Access.BUTTON)
        w.wait_for(candidate.name, Access.ENTRY)
        w.shot("01-review")
        require(not candidate.exists() and digest(held) == stamp[0], "Review created a file")
        w.key(wc.VK_ESCAPE)
        w.wait_for("开始压缩", Access.BUTTON)
        candidate.write_bytes(b"another output claimed the suggested name")
        claim = digest(candidate), candidate.stat().st_mtime_ns
        w.button("开始压缩", Access.BUTTON)
        w.wait_for(fresh.name, Access.ENTRY)
        w.shot("02-revised")
        w.button("按计划创建", Access.BUTTON)
        w.wait_for("查看结果", Access.BUTTON)
        w.shot("03-result")
    require((digest(held), held.stat().st_mtime_ns) == stamp and
            (digest(candidate), candidate.stat().st_mtime_ns) == claim,
            "A reserved name was overwritten")
    require(source.read_bytes() == TEXT, "Original changed")
    same_archive(fresh, {source.name: TEXT})
    result.update(existing_intact=True, competing_output_intact=True, destination=fresh.name)


def late_claim(exe, root, out, result):
    source = root/"draft.txt"
    held = root/"draft.txt.zip"
    next_name = root/"draft.txt (2).zip"
    source.write_bytes(TEXT)
    held.write_bytes(b"existing")
    with launch(exe, ["--compress-files", source], root/"profile", out, result) as w:
        w.button("开始压缩", Access.BUTTON)
        w.wait_for(next_name.name, Access.ENTRY)
        require(not next_name.exists(), "Review reserved the output prematurely")
        w.shot("01-planned")
        next_name.write_bytes(b"claimed after review")
        before = {p: (digest(p), p.stat().st_mtime_ns) for p in (source, held, next_name)}
        w.button("按计划创建", Access.BUTTON)
        w.wait_for("目标已存在同名文件。请核对名称，或更换保存位置后重试。")
        w.shot("02-refused")
        def inventory():
            return {p: (digest(p), p.stat().st_mtime_ns) for p in root.iterdir() if p.is_file()}
        require(before == inventory(), "Unreviewed change during publication")
        w.button("调整并重试未创建的项目", Access.BUTTON)
        w.wait_for("开始压缩", Access.BUTTON)
        w.wait_for("文件  draft.txt", Access.ENTRY)
        w.button("开始压缩", Access.BUTTON)
        fresh = root/"draft.txt (3).zip"
        w.wait_for(fresh.name, Access.ENTRY)
        w.shot("03-replan")
        require(before == inventory(), "Replanning changed the original or claimed outputs")
        w.button("按计划创建", Access.BUTTON)
        w.wait_for("查看结果", Access.BUTTON)
        w.shot("04-created")
    after = inventory()
    require(fresh in after, "Newly reviewed archive is missing")
    del after[fresh]
    require(before == after, "A reviewed output changed or was published under a different name")
    same_archive(fresh, {source.name: TEXT})
    result.update(original_and_both_claims_unchanged=True, retry_verified=True)


def compact(exe, root, out, result):
    profile = root/"profile"
    seed(profile, theme="dark")
    folder = root/"设计交接"/"归档与发布"/"设计稿第六版"/"待核对"
    a, b = (folder/team/"周报"/"进度.txt" for team in ("甲组", "乙组"))
    c, d = folder/"清单.txt", folder/"说明.txt"
    inputs = {p: f"body {i}".encode() + TEXT for i, p in enumerate((a, b, c, d))}
    for p, body in inputs.items():
        p.parent.mkdir(parents=True, exist_ok=True)
        p.write_bytes(body)
    with launch(exe, ["--compress-files", *inputs], profile, out, result) as w:
        w.wait_for("2 个来源的包内路径冲突")
        w.shot("01-folded")
        w.input.resize(round(480*w.input.scale), round(685*w.input.scale))
        w.shot("02-narrow")
        w.key(wc.VK_HOME)
        w.key(wc.VK_DOWN)
        w.key(wc.VK_DELETE)
        w.wait_for("共 3 项")
        w.shot("03-undo")
        w.button("撤销移除")
        w.wait_for("共 4 项")
        w.key(wc.VK_HOME)
        w.key(wc.VK_DOWN)
        w.key(wc.VK_DELETE)
        w.wait_for("共 3 项")
        click(w, "保存位置", Access.EDIT)
        until(lambda: w.wait_for("保存位置", Access.EDIT).focus, "Directory did not receive focus")
        w.key(wc.VK_END)
        w.shot("04-editing")
        click(w, "文件名", Access.EDIT)
        until(lambda: w.wait_for("文件名", Access.EDIT).focus, "File name did not receive focus")
        w.shot("05-blurred")
        complete(w)
        w.shot("06-created")
    require(all(p.read_bytes() == data for p, data in inputs.items()), "Changed an input file")
    target = a.parent/"周报.zip"
    same_archive(target, {p.name: inputs[p] for p in (a, c, d)})
    result.update(verified=3, theme="dark", archive_sha256=digest(target))


if __name__ == "__main__":
    raise SystemExit(main({fn.__name__: fn for fn in (compound, full_path, invalid, collision, late_claim, compact)}))
