"""Check live theme changes in four Windows HWNDs on the private desktop.

The batch input stays unsent while switching. We later add its ordinary
fixture to the list without starting a job. No integration setting is changed.
"""
import ctypes as c
from ctypes import wintypes as wt
import hashlib
import sys

from PIL import Image
import win32con as wc

from creation_controls import read_prefs, seed
from workbench import Access, cached_observation, archive, launch, main, require, until
from workbench_batch import batch
from workbench_focus_windows import (
    ENTRY, FILES, SYSTEM, auxiliary, characters, row, selected,
)


def frame(w, attr):
    """Read only this window. Older DWM versions may not expose the attribute."""
    w.app.check(w.hwnd)
    get = c.WinDLL("dwmapi").DwmGetWindowAttribute
    get.argtypes = [wt.HWND, wt.DWORD, wt.LPVOID, wt.DWORD]
    get.restype = wt.LONG
    value = c.c_int()
    hr = get(w.hwnd, attr, c.byref(value), c.sizeof(value))
    return dict(hr=hr, value=value.value if hr == 0 else None)


def palettes(windows, result, prefix, scheme, backdrop):
    record = dict(scheme=scheme, expected_backdrop=backdrop, windows={})
    result.setdefault("styles", {})[prefix] = record
    for name, view in windows.items():
        item = record["windows"][name] = dict(
            frame=frame(view, 20), backdrop=frame(view, 38), window=view.app.info(view.hwnd))
        if sys.getwindowsversion().build >= 22621 and item["backdrop"]["hr"] == 0:
            require(item["backdrop"]["value"] == backdrop, f"DWM backdrop {prefix} {name}: {item}")
        if sys.getwindowsversion().build >= 22000 and item["frame"]["hr"] == 0:
            require(bool(item["frame"]["value"]) == (scheme == "dark"), f"Frame {prefix} {name}: {item}")
        filename = prefix + "-" + name
        view.shot(filename, settle=.08)
        with Image.open(view.out/(filename+".png")) as image:
            histogram = image.convert("L").histogram()
            area = image.width * image.height
            dark = sum(histogram[:76])/area
            light = sum(histogram[215:])/area
        item.update(dark=dark, light=light)
        require((dark > .55 and light < .15) if scheme == "dark" else (light > .55 and dark < .15),
                f"Client {prefix} {name}: {item}")


@cached_observation
def pane_selection(files, member):
    ax = files.ax
    ax.app.check(ax.hwnd)
    api = ax.api
    query = ax.client.CreateCacheRequest()
    prop = getattr(api, "UIA_SelectionItemIsSelectedPropertyId", 30079)
    for key in (api.UIA_ProcessIdPropertyId, api.UIA_NamePropertyId, prop):
        query.AddProperty(key)
    rows = ax.root.FindAllBuildCache(api.TreeScope_Children, ax.filter, query)
    items = [rows.GetElement(index) for index in range(rows.Length)]
    names = [it.CachedName for it in items if it.CachedProcessId == ax.app.pid and
             it.CachedName.startswith("左侧 ") and it.GetCachedPropertyValue(prop) is True]
    files.record.setdefault("pane_selections", []).append(names)
    require(names == [member], f"Unexpected Files selection {names}")


def cycle(main, files, integration, sample, result):
    member = row(files, "左", "inside.txt")
    files.button(member, Access.ENTRY)
    files.wait_for("左侧，2 项，已选 1 项")
    pane_selection(files, member)
    main.button("主菜单", Access.BUTTON)
    with batch(main) as b:
        until(lambda: len(b.rows()) == 1, "Missing input from the open archive", 4)
        b.key(wc.VK_DELETE)
        until(lambda: not b.rows(), "Could not remove the inherited input", 4)
        b.button("输入路径  Ctrl+L")
        characters(b, ENTRY, str(sample))
        views = dict(workspace=main, files=files, batch=b, integration=integration)
        require(len({v.hwnd for v in views.values()}) == 4, "Expected four independent windows")
        main.button("设置", Access.BUTTON)
        main.wait_for("浅色", Access.BUTTON)
        palettes(views, result, "01-light", "light", 1)
        main.button("深色", Access.BUTTON)
        palettes(views, result, "02-dark", "dark", 1)
        main.button("云母", Access.BUTTON)
        palettes(views, result, "03-mica", "dark", 2)
        main.button("亚克力", Access.BUTTON)
        palettes(views, result, "04-acrylic", "dark", 3)
        main.button("浅色", Access.BUTTON)
        palettes(views, result, "05-light", "light", 3)
        main.button("云母", Access.BUTTON)
        palettes(views, result, "06-mica", "light", 2)
        pane_selection(files, member)
        require(row(files, "左", "inside.txt") == member, "Changed the file view")
        b.wait_for(ENTRY, Access.EDIT)
        b.button("添加", Access.BUTTON)
        until(lambda: len(b.rows()) == 1 and str(sample) in b.rows()[0],
              "The pending batch input did not survive the theme switch", 4)
        b.shot("07-batch-retained")
        main.button(sample.name, Access.TAB)
        main.wait_for("解压选中", Access.BUTTON)
        selected(main, {"选择 inside.txt": 1})
        main.shot("08-selection-retained")


def multiwindow(exe, root, out, result):
    profile = root/"profile"
    seed(profile, theme="light", material="solid")
    sample = root/"主题切换.zip"
    original = archive({"inside.txt": b"retained", "data.txt": b"private"})
    sample.write_bytes(original)
    with launch(exe, [sample], profile, out, result) as w:
        w.button("inside.txt", Access.ENTRY)
        w.wait_for("解压选中", Access.BUTTON)
        w.button("工具箱")
        w.button("搜索工具", Access.EDIT)
        characters(w, "搜索工具", "文件关联")
        w.wait_for("找到 1 个工具")
        w.button("文件关联", Access.BUTTON)
        with auxiliary(w, SYSTEM) as integration:
            integration.wait_for("文件关联", Access.TAB)
            integration.absent("保存所选格式")
            w.button(sample.name, Access.TAB)
            w.button("主菜单", Access.BUTTON)
            w.button("双栏文件管理")
            with auxiliary(w, FILES) as files:
                cycle(w, files, integration, sample, result)
    require(sample.read_bytes() == original, "The archive changed during a preference update")
    settings = read_prefs(profile)
    require(settings["theme"] == "light" and settings["material"] == "mica", "Incorrect saved theme")
    result.update(original=hashlib.sha256(original).hexdigest(), selection=True, typed_path=True)


if __name__ == "__main__":
    raise SystemExit(main({"multiwindow": multiwindow}))
