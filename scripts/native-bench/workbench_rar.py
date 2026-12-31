"""Exercise the native RAR/REV recovery and read-only repack workflow on local fixtures."""
import os
from pathlib import Path
import subprocess
import zipfile

from host import digest, environment
from workbench import Access, launch, main, require, same_tree, until


def fixtures():
    home = Path(os.environ.get("CARGO_HOME", Path.home()/".cargo"))
    sources = list((home/"registry/src").glob("*/rars-0.11.0/tests/fixtures/rar50"))
    require(sources, "Restore locked rars 0.11.0 crate fixtures first")
    return sources[0]


def files(folder):
    return {f.name: digest(f) for f in folder.iterdir() if f.is_file()}


def family(source, missing):
    source.mkdir()
    complete = {}
    for part in fixtures().glob("multivol_rev.*"):
        if part.suffix == ".rar":
            complete[part.name] = digest(part)
        if part.name not in missing:
            (source/part.name).write_bytes(part.read_bytes())
    require(len(complete) == 5 and set(missing) <= set(complete), "Unexpected REV fixtures")
    return complete


def split_volumes(exe, root, out, result):
    """Opening a later segment or correcting a gap must not modify either set."""
    source, incomplete = root/"complete", root/"partial"
    source.mkdir()
    incomplete.mkdir()
    (source/"data.txt").write_bytes(bytes(range(251))*800)
    seven = exe.parent/"runtime/7zip/7z.exe"
    subprocess.run([seven,"a","-mx0","-v64k","sample.7z","data.txt"],
                   cwd=source, env=environment(root/"staging",False,{}),
                   creationflags=subprocess.CREATE_NO_WINDOW, capture_output=True,
                   check=True, timeout=45)
    for part in source.glob("sample.7z.*"):
        if part.suffix != ".002":
            (incomplete/part.name).write_bytes(part.read_bytes())
    full, partial = files(source), files(incomplete)
    require(len(full)==5 and len(partial)==3, "Wrong split archive size")
    for prefix,selected,change in [
        ("later",source/"sample.7z.002",False),
        ("gap",incomplete/"sample.7z.001",True),
    ]:
        with launch(exe,[selected],root/prefix,out,result) as w:
            w.wait_for("补齐分卷…")
            w.shot(prefix+"-01")
            w.button("补齐分卷…")
            w.wait_for("入口文件  sample.7z.001")
            if change:
                require(w.wait_for("分卷文件夹", Access.EDIT).focus,
                        "New volume location not focused")
                w.input.text(str(source))
            w.shot(prefix+"-02")
            w.button("打开首卷")
            w.wait_for("data.txt", Access.ENTRY)
            w.wait_for("sample.7z.001",Access.TAB)
            w.shot(prefix+"-03")
        require(files(source)==full and files(incomplete)==partial, "Changed split volumes")
    result.update(corrected_parts=["sample.7z.002","sample.7z.001"],
                  expected=full, sources_preserved=True)


def rr(exe, root, out, result):
    path = root/"with_recovery.rar"
    original = (fixtures()/path.name).read_bytes()
    data = bytearray(original)
    data[100] ^= 45
    path.write_bytes(data)
    previous = root/"with_recovery-恢复"
    previous.mkdir()
    (previous/"keep").write_bytes(b"keep")
    restored = root/"with_recovery-恢复 (1)"
    with launch(exe, [], root/"profile", out, result) as w:
        w.button("工具箱")
        w.button("恢复 RAR")
        require(w.wait_for("RAR 或 REV",Access.EDIT).focus, "Initial RAR focus")
        w.input.text(str(path))
        w.shot("01-suggested",.45)
        require(not restored.exists(), "Suggestion created the folder")
        w.button("开始恢复")
        w.wait_for("已使用 RAR 恢复记录修复副本。")
        w.wait_for("恢复后的完整压缩包已通过校验。")
        w.wait_for("原包  已保留")
        w.shot("02-checked")
        same_tree(restored,{path.name:original})
        w.button("打开恢复副本")
        w.wait_for(path.name,Access.TAB)
        until(lambda: any(i.role == Access.ENTRY for i in w.ax.snapshot()),
              "Repaired RAR did not load")
        w.shot("03-opened")
    same_tree(previous, {"keep":b"keep"})
    require(path.read_bytes()==data, "Changed damaged RAR")
    result.update(method="RR", matching_reference=digest(restored/path.name),
                  source_preserved=True, old_folder_preserved=True)


def explicit_directory(exe, root, out, result, *, missing=(1,)):
    source = root/"src"
    complete = family(source, {f"multivol_rev.part{i}.rar" for i in missing})
    rev = source/"multivol_rev.part1.rev"
    before = files(source)
    custom = root/"chosen"
    with launch(exe, [], root/"profile", out, result) as w:
        w.button("工具箱")
        w.button("恢复 RAR")
        w.button("全新目录",Access.EDIT)
        w.input.text(str(custom))
        w.button("RAR 或 REV",Access.EDIT)
        w.input.text(str(rev))
        w.shot("01-custom",.43)
        w.button("开始恢复")
        count = len(missing)
        if count > 2:
            message = f"恢复卷不足，还需 {count - 2} 个有效的 REV 文件"
            until(lambda: any(message in row.name for row in w.ax.snapshot()),
                  "Missing insufficient-volume warning")
            w.absent("打开恢复副本")
            w.shot("02-insufficient")
        else:
            w.wait_for(f"已使用 REV 恢复卷重建 {count} 个分卷。")
            w.wait_for("入口文件  multivol_rev.part1.rar")
            w.shot("02-supplied-rev")
            w.button("打开恢复副本")
            w.wait_for("random_16k.bin", Access.ENTRY)
    if count > 2:
        require(not custom.exists() or not list(custom.iterdir()), "Partial family published")
    else:
        require(files(custom) == complete, "Recovered volumes differ from reference hashes")
    require(files(source) == before and not any(p.is_dir() for p in source.iterdir()),
            "Typed destination overwritten or sources changed")
    result.update(method="REV", missing=list(missing), restored=complete if count <= 2 else {},
                  typed_folder_preserved=True, source_preserved=True)


def replace_set(exe, root, out, result):
    source, alternate = root/"missing",root/"complete"
    missing = ["multivol_rev.part2.rar", "multivol_rev.part3.rar"]
    expected = family(source, missing)
    family(alternate, [])
    before, before_full = files(source), files(alternate)
    with launch(exe,[source/"multivol_rev.part1.rar"],root/"profile",out,result) as w:
        w.wait_for("补齐分卷…")
        w.shot("01-gap")
        w.button("补齐分卷…")
        require(w.wait_for("分卷文件夹", Access.EDIT).focus, "New folder field not focused")
        w.input.text(str(alternate))
        w.shot("02-new-location")
        w.button("打开首卷")
        w.wait_for("random_16k.bin", Access.ENTRY)
        w.shot("03-opened")
    require(files(source)==before and files(alternate)==before_full,
            "Changing volume location changed either set")
    result.update(expected=expected, missing=missing, sources_preserved=True)


def recover_repack(exe, root, out, result):
    source = root/"source"
    missing = ["multivol_rev.part2.rar","multivol_rev.part3.rar"]
    expected = family(source, missing)
    before = files(source)
    first = source/"multivol_rev.part1.rar"
    restored = source/"multivol_rev.part1-恢复"
    with launch(exe,[first],root/"profile",out,result) as w:
        w.wait_for("恢复 RAR…")
        w.shot("01-missing")
        w.button("恢复 RAR…")
        w.button("开始恢复")
        w.wait_for("已使用 REV 恢复卷重建 2 个分卷。")
        w.wait_for("恢复后的完整压缩包已通过校验。")
        w.shot("02-rebuilt")
        require(files(restored)==expected, "Restored volume differs")
        w.button("打开恢复副本")
        w.wait_for("random_16k.bin", Access.ENTRY)
        w.shot("03-recovered")
        w.button("压缩包更多操作",Access.BUTTON)
        w.button("解压后重新打包…",Access.MENU)
        w.shot("04-repack",.35)
        w.button("完整解压")
        w.wait_for("开始压缩")
        expanded = list(restored.rglob("random_16k.bin"))
        require(len(expanded)==1 and expanded[0].stat().st_size==16384, "Check repack input")
        require(not list(root.rglob("*.zip")), "Repacked before choosing new archive options")
        w.shot("05-confirm")
        w.button("开始压缩")
        def repacked():
            paths=list(root.rglob("*.zip"))
            if len(paths)!=1:
                return False
            with zipfile.ZipFile(paths[0]) as z:
                members=[e for e in z.infolist() if not e.is_dir()]
                return (len(members)==1 and members[0].filename.endswith("/random_16k.bin")
                        and z.read(members[0])==expanded[0].read_bytes() and z.testzip() is None)
        until(repacked,"ZIP does not contain the restored file")
        w.shot("06-finished")
    require(files(source)==before, "Source volume set changed")
    require({n:digest(restored/n) for n in expected}==expected, "Restored set changed")
    result.update(method="REV", restored=expected, source_preserved=True, missing=missing,
                  new_zip=digest(next(root.rglob("*.zip"))), input_preserved=digest(expanded[0]))


if __name__ == "__main__":
    raise SystemExit(main({case.__name__:case for case in
                           (rr, explicit_directory, replace_set, recover_repack, split_volumes)}))
