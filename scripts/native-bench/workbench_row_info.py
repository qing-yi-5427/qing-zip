"""Read the real AccessKit adapter's archive metadata on a private desktop."""
from zipfile import ZipFile, ZipInfo

from browser import only, view
from host import digest
from workbench import Access, launch, main, require, until

FOLDER, EMPTY, SMALL = NAMES = ("资料/", "a.txt", "b.txt")


def metadata(w):
    ax = w.ax
    ax.app.check(ax.hwnd)
    api = ax.api
    query = ax.client.CreateCacheRequest()
    ordinal = getattr(api, "UIA_PositionInSetPropertyId", 30152)
    detail = getattr(api, "UIA_FullDescriptionPropertyId", 30159)
    for prop in (api.UIA_ProcessIdPropertyId, api.UIA_ControlTypePropertyId,
                 api.UIA_NamePropertyId, ordinal, detail):
        query.AddProperty(prop)
    rows = ax.root.FindAllBuildCache(api.TreeScope_Children, ax.filter, query)
    entries = {}
    for i in range(rows.Length):
        entry = rows.GetElement(i)
        if entry.CachedProcessId == ax.app.pid and entry.CachedControlType == Access.ENTRY:
            name = entry.CachedName
            require(name not in entries, "Duplicate accessible archive member")
            entries[name] = (entry.GetCachedPropertyValue(ordinal), entry.GetCachedPropertyValue(detail))
    return entries


def check(w, stage, names, result):
    sizes = {FOLDER: "文件夹", EMPTY: "大小 0 字节，压缩后 0 字节",
             SMALL: "大小 23 字节，压缩后 23 字节"}
    expected = {name: (i, f"第 {i} 项，共 {len(names)} 项，{sizes[name]}")
                for i, name in enumerate(names, 1)}
    only(w, *names)
    observed = w.ax.read_fragment(lambda: metadata(w), record=w.record)
    result[stage] = observed
    require(observed == expected, f"Wrong accessible metadata: {observed}")
    w.shot(stage)


def files(exe, root, out, result):
    sample = root / "资料包.zip"
    with ZipFile(sample, "x") as z:
        z.writestr(ZipInfo(SMALL), bytes(range(23)))
        z.writestr(ZipInfo(EMPTY), b"")
        z.writestr(ZipInfo(FOLDER + "inside.txt"), b"directory")
    before = digest(sample)
    with launch(exe, [sample], root / "profile", out, result) as w:
        check(w, "01-initial", NAMES, result)
        w.button("按名称排序", Access.BUTTON)
        until(lambda: w.wait_for(SMALL, Access.ENTRY).rect[1] < w.wait_for(EMPTY, Access.ENTRY).rect[1],
              "File order did not change")
        desc = [FOLDER, SMALL, EMPTY]
        check(w, "02-sorted", desc, result)
        view(w, "大图标")
        w.wait_for("缩小图标", Access.BUTTON)
        check(w, "03-icons", desc, result)
    require(digest(sample) == before, "Changed archive")
    result["original"] = before


if __name__ == "__main__":
    raise SystemExit(main({"files": files}))
