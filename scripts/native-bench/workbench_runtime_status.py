"""Check actual capability declarations from incomplete *copies* of the kit.

Only regular files are copied, into an empty disposable location. The query
reads the engine status, with no archive execution or settings changes.
"""
import hashlib
from pathlib import Path
import shutil

import win32con as wc

from workbench import Access, ROOT, launch, main, require, until
from workbench_tool_return import private


TEMPLATE = "目前只能读取自解压包。要创建自解压包，请从完整安装包或便携包恢复 runtime/7zip/7z.sfx。"
FALLBACK = "正在使用备用引擎。部分扩展格式和压缩方法需要完整的 NanaZip 运行组件。"
SEVEN = ("7zip/7z.exe", "7zip/7z.dll", "7zip/7z.sfx")
NANA = ("nanazip/NanaZip.Universal.Console.exe", "nanazip/K7Base.dll", "nanazip/K7User.dll",
        "nanazip/NanaZip.Codecs.dll", "nanazip/NanaZip.Core.dll", "nanazip/NanaZip.ZS.Codecs.dll")


def digest(path):
    with path.open("rb") as stream:
        return hashlib.file_digest(stream, "sha256").hexdigest()


def inspect(exe, root, out, result, *, fallback):
    require(root == root.resolve(strict=True) and root.is_relative_to((ROOT/"evidence").resolve())
            and root.name.startswith("qing-native-") and not any(root.iterdir()),
            "Dedicated temporary folder required")
    package = root/"portable"
    files = [Path(exe.name), *[Path("runtime")/x for x in (SEVEN if fallback else NANA)]]
    pinned = {}
    for name in files:
        source = exe.parent/name
        staged = package/name
        require(source.is_file() and source.resolve() == source and staged.resolve().is_relative_to(root),
                "Unexpected runtime file")
        pinned[name.as_posix()] = digest(source)
        staged.parent.mkdir(parents=True, exist_ok=True)
        with source.open("rb") as inp, staged.open("xb") as out_file:
            shutil.copyfileobj(inp, out_file)
        require(digest(staged) == pinned[name.as_posix()], "Mismatched copy")

    profile = root/"profile"
    app = package/exe.name
    engine = package/"runtime"/(SEVEN if fallback else NANA)[0]
    with launch(app, [], profile, out, result) as w:
        private(w, app, profile)
        w.button("工具箱", Access.BUTTON)
        w.button("格式支持", Access.BUTTON)
        w.wait_for("格式与能力")
        backend = "7-Zip" if fallback else "NanaZip"
        until(lambda: any(x.name.startswith("当前引擎  " + backend) for x in w.ax.snapshot()),
              "Did not use staged runtime")
        w.wait_for(FALLBACK if fallback else TEMPLATE)
        w.absent(TEMPLATE if fallback else FALLBACK)
        lines = [x.name for x in w.ax.snapshot() if x.name.startswith(("可读取  ", "可创建  "))]
        read, = [s for s in lines if s.startswith("可读取  ")]
        write, = [s for s in lines if s.startswith("可创建  ")]
        require(all("zip" in s and "7z" in s for s in lines), "Regular formats missing")
        require(("wasm" in read) == (not fallback), "Wrong extended format declaration")
        require("sfx" in read and ("sfx" in write) == fallback, "Wrong SFX capability")
        w.shot("01-declared")
        w.button("查看引擎路径与技术说明")
        w.wait_for("引擎路径  " + str(engine))
        w.wheel(6)
        w.shot("02-location")
        w.key(wc.VK_ESCAPE)
        w.wait_for("格式支持", Access.BUTTON)
    for folder in (exe.parent, package):
        require({n.as_posix(): digest(folder/n) for n in files} == pinned, "Runtime modified")
    result.update(files=pinned, backend=backend, formats=lines, sfx_write=fallback)


def template(exe, root, out, result):
    inspect(exe, root, out, result, fallback=False)


def fallback(exe, root, out, result):
    inspect(exe, root, out, result, fallback=True)


if __name__ == "__main__":
    raise SystemExit(main({"template": template, "fallback": fallback}))
