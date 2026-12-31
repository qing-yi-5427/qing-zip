"""Create ordinary archives and check the integrity receipt against independent readback.

All controls run in workbench's disposable private desktop. Only bundled,
provenance-checked readers decode to memory. ISO files are never mounted.
"""
from functools import partial
from io import BytesIO
import random
import tarfile
import zipfile

import win32con as wc

from creation_controls import begin, choose, click, current, number
from creation_reader import contents, hashed, seven_metadata
from workbench import Access, cached_observation, launch, main, require, until
from workbench_formats import PAYLOAD, SUFFIXES, decode
from workbench_many_results import detail, stamps, tall


CHECK = "压缩后检查完整性"
PASSED = "新建压缩包已通过完整性检查。"
CHECKBOX = 50002
MIB = 1 << 20


@cached_observation
def checked(w):
    ax = w.ax
    ax.app.check(ax.hwnd)
    api = ax.api
    query = ax.client.CreateCacheRequest()
    state = getattr(api, "UIA_ToggleToggleStatePropertyId", 30086)
    for key in (api.UIA_ProcessIdPropertyId, api.UIA_NamePropertyId,
                api.UIA_ControlTypePropertyId, state):
        query.AddProperty(key)
    nodes = ax.root.FindAllBuildCache(api.TreeScope_Children, ax.filter, query)
    values = []
    for i in range(nodes.Length):
        node = nodes.GetElement(i)
        if (node.CachedProcessId == ax.app.pid and node.CachedName == CHECK
                and node.CachedControlType == CHECKBOX):
            values.append(node.GetCachedPropertyValue(state))
    require(values in ([0], [1]), f"Missing or ambiguous verification toggle: {values}")
    return int(values[0])


def set_check(w, verify, result):
    w.wait_for(CHECK, CHECKBOX)
    states = result["check_states"] = [checked(w)]
    # Always exercise turning verification on, even when the current default is on.
    for desired in ([0, 1] if verify else [0]):
        if states[-1] != desired:
            click(w, CHECK, CHECKBOX)
            until(lambda: checked(w) == desired, "Verification setting did not change", timeout=3)
            states.append(checked(w))
    require(states[-1] == int(verify), "Verification choice lost")


def receipt(w, outputs, verify, result):
    # Never invoke the shell's "show result" action.
    until(lambda: any(i.name == "查看结果" for i in w.ax.snapshot()),
          "No published creation result", timeout=35)
    w.shot("03-finished")
    w.button("详情", Access.BUTTON)
    w.wait_for("关闭对话框")
    tall(w)
    first = "结果  " + str(outputs[0])
    w.wait_for(first)
    if verify:
        w.wait_for(PASSED)
    rows = w.ax.snapshot()
    status = [i.name for i in rows if i.name.startswith("状态  已完成  ·  ")]
    verified = sum(i.name == PASSED for i in rows)
    require(len(status) == 1 and sum(i.name == first for i in rows) == 1,
            "Expected one successful task and its exact first output")
    require(verified == int(verify), "Integrity receipt and submitted choice disagree")
    sizes = [i.name for i in rows if i.name.startswith(("压缩包大小  ", "分卷合计  "))]
    total = sum(path.stat().st_size for path in outputs)
    if verify:
        prefix = "分卷合计  " if len(outputs) > 1 else "压缩包大小  "
        suffix = f"  ·  {total} 字节"
        require(len(sizes) == 1 and sizes[0].startswith(prefix) and sizes[0].endswith(suffix)
                and sizes[0][len(prefix):-len(suffix)].strip(),
                f"Wrong verified size for {total} bytes: {sizes}")
    else:
        require(not sizes, f"Unexpected verified size without verification: {sizes}")
    result.update(task_status=status[0], verified=bool(verified), first_output=first,
                  verified_size=sizes[0] if verify else None, published_bytes=total)
    w.shot("04-receipt")
    labels = [i.name for i in rows if i.role == Access.ENTRY]
    expected = [f"第 {i} 卷" for i in range(1, len(outputs)+1)] if len(outputs) > 1 else []
    require(sorted(labels) == expected, f"Unexpected volume list: {labels}")
    result["volume_rows"] = []
    for i, label in enumerate(expected):
        w.key(wc.VK_DOWN if i else wc.VK_HOME)
        text = detail(w, label, outputs[i])
        require(text == label + "\n" + str(outputs[i]), f"Volume detail mismatch: {text!r}")
        result["volume_rows"].append(text)
    if expected:
        w.shot("05-last-volume")


def read_split(exe, root, outputs, name, fmt, result):
    if fmt == "7z":
        _, members = seven_metadata(exe, root, outputs[0])
        require([m["Path"] for m in members] == [name] and members[0].get("Folder") != "+",
                "Different split 7z contents")
        result.update(decoder="7-Zip", method=members[0]["Method"], members=[name])
        return contents(exe, root, outputs[0])
    # Assemble ordinary bytes in numerical order. No reconstructed files or links.
    stream = BytesIO(b"".join(p.read_bytes() for p in outputs))
    if fmt == "zip":
        with zipfile.ZipFile(stream) as archive:
            require(archive.namelist() == [name], "Unexpected split ZIP contents")
            result.update(decoder="zipfile", members=[name], method=archive.getinfo(name).compress_type)
            return archive.read(name)  # includes CRC verification
    require(fmt == "tar", f"Unexpected split format: {fmt}")
    with tarfile.open(mode="r:", fileobj=stream) as archive:
        require(archive.getnames() == [name] and archive.getmember(name).isfile(),
                "Unexpected split TAR contents")
        result.update(decoder="tarfile", members=[name])
        return archive.extractfile(name).read()


def read_folder(exe, root, path, member, fmt, result):
    if fmt == "zip":
        with zipfile.ZipFile(path) as archive:
            folders = [i.filename for i in archive.infolist() if i.is_dir()]
            files = [i.filename for i in archive.infolist() if not i.is_dir()]
            data = archive.read(member)
        result["decoder"] = "zipfile"
    else:
        require(path.read_bytes().startswith(b"7z\xbc\xaf\x27\x1c"), "Missing 7z header")
        _, rows = seven_metadata(exe, root, path)
        folders, files = [], []
        for row in rows:
            name = row["Path"].replace("\\", "/")
            if row.get("Folder") == "+" or row.get("Attributes", "").startswith("D"):
                folders.append(name.rstrip("/") + "/")
            else:
                files.append(name)
        data = contents(exe, root, path)
        result["decoder"] = "7-Zip"
    require(files == [member] and folders in ([], [member.split("/")[0] + "/"]),
            f"Unexpected archive entries: {folders}, {files}")
    result["members"] = folders + files
    return data


def created(exe, root, out, result, *, fmt, split=0, verify=True, folder=False):
    # Long volume paths make the full selection text visible in the details sheet.
    name = ("sample-" + "abcdefghij" * 8 if split else "sample") + ".txt"
    source = root / ("folder" if folder else name)
    if folder:
        source.mkdir()
    file = source / name if folder else source
    payload = random.Random(21831).randbytes(2*MIB + 113_017) if split == 3 else PAYLOAD
    with file.open("xb") as stream:
        stream.write(payload)
    initial = stamps([file])
    target = root / (source.name + SUFFIXES[fmt])
    outputs = [root / f"{target.name}.{i:03}" for i in range(1, split+1)] if split else [target]
    result.update(format=fmt, verify=verify, source_sha256=hashed(payload), source_bytes=len(payload))
    action = "--compress-folder" if folder else "--compress-files"
    with launch(exe, [action, source], root/"profile", out, result) as w:
        begin(w, shell=True)
        if fmt != "zip":
            choose(w, "格式", fmt.upper())
        require(current(w, "格式") == fmt.upper(), "Format changed")
        if split:
            number(w, "分卷大小", 1)
        set_check(w, verify, result)
        w.shot("01-settings")
        w.button("开始压缩", Access.BUTTON)
        if split:
            w.wait_for("按计划创建", Access.BUTTON)
            w.wait_for("每卷上限  1 MiB")
            w.wait_for(outputs[0].name, Access.ENTRY)
            require(set(root.iterdir()) == {source, root/"profile"} and stamps([file]) == initial,
                    "Changed input or published before volume review")
            w.shot("02-plan")
            w.button("按计划创建", Access.BUTTON)
        receipt(w, outputs, verify, result)
    expected = {source, root/"profile", *outputs}
    require(set(root.iterdir()) == expected, f"Unexpected publication: {[p.name for p in root.iterdir()]}")
    before = stamps(outputs)
    sizes = [p.stat().st_size for p in outputs]
    result["outputs"] = [dict(name=p.name, bytes=n, sha256=before[p.name][2])
                         for p, n in zip(outputs, sizes)]
    if split:
        require(sizes[:-1] == [MIB]*(split-1) and 0 < sizes[-1] < MIB,
                f"Incorrect volume boundaries: {sizes}")
        data = read_split(exe, root, outputs, name, fmt, result)
    elif folder:
        data = read_folder(exe, root, target, f"{source.name}/{name}", fmt, result)
    else:
        if fmt == "iso":
            with target.open("rb") as stream:
                stream.seek(16 * 2048)
                require(sizes[0] % 2048 == 0 and stream.read(7) == b"\x01CD001\x01",
                        "Misaligned or invalid ISO volume descriptor")
        data = decode(exe, root, target, name, fmt, result)
    result.update(decoded_sha256=hashed(data), bytes=len(data))
    require(data == payload == file.read_bytes(), "Decoded bytes or source differ")
    require(stamps([file]) == initial and stamps(outputs) == before, "Source or publication changed")
    require(set(root.iterdir()) - {root/"reader-profile"} == expected and
            (not folder or set(source.iterdir()) == {file}), "Unexpected files after readback")


CASES = {fmt: partial(created, fmt=fmt) for fmt in ("iso", "lzh", "zip", "7z", "tgz", "tzst", "wim", "zipx")}
for fmt in ("zip", "7z", "tar"):
    CASES[fmt + "_split"] = partial(created, fmt=fmt, split=3)
for fmt in ("zip", "7z"):
    CASES[fmt + "_folder"] = partial(created, fmt=fmt, folder=True)
for fmt in ("zip", "iso"):
    CASES[fmt + "_unchecked"] = partial(created, fmt=fmt, verify=False)
CASES["zip_single_volume"] = partial(created, fmt="zip", split=1)


if __name__ == "__main__":
    raise SystemExit(main(CASES))
