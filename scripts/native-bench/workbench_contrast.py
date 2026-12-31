"""Render synthetic Windows contrast colors in disposable native Debug windows.

No OS setting is written. A theme broadcast is addressed only to our window.
The fixture path is compiled out of Release builds.
"""
from functools import partial

from PIL import Image
import win32con as wc
import win32gui

from creation_controls import read_prefs, seed
from host import private_app
from workbench_appearance import resize
from workbench_theme_windows import frame
from workbench import Access, TEXT, Window, archive, main, require

COLORS = {
    "ink": ("light", (0, 0, 0), (255, 227, 66)),
    "paper": ("dark", (255, 255, 255), (38, 53, 163)),
}


def validate(path, background, action):
    with Image.open(path) as image:
        counts = {rgb: n for n, rgb in image.getcolors(maxcolors=image.width*image.height)}
        paper = counts.get(background, 0)
        fill = counts.get(action, 0)
        require(paper > image.width*image.height*.55 and fill >= 900,
                f"Missing contrast background or primary action: {paper}, {fill}")
        return dict(background=paper, action=fill)


def check_frame(path, background):
    ink = (255 - background[0],) * 3
    with Image.open(path) as image:
        pixels = image.load()
        mid = image.height // 2
        span = image.height // 6
        # Check for continuous vertical strokes on both sides of the sheet.
        # A black shadow alone disappears against a black window.
        strokes = [x for x in range(image.width // 40, image.width * 39 // 40)
                   if all(pixels[x, y] == ink for y in range(mid - span, mid + span))]
        require(any(x < image.width * .29 for x in strokes) and
                any(x > image.width * .71 for x in strokes),
                f"Missing contrast outline on the dialog: {strokes}")


def exercise(exe, root, out, result, *, mode):
    theme, paper, primary = COLORS[mode]
    profile = root / "profile"
    seed(profile, theme=theme, material="mica")
    sample = root / "备份清单.zip"
    expected = archive({"交付说明.txt": TEXT, "交付目录/校对.txt": TEXT})
    sample.write_bytes(expected)
    result["runs"] = []
    for home in [True, False]:
        record = {}
        result["runs"].append(record)
        with private_app(exe, [] if home else [sample], profile, record,
                         extra_env={"QING_ZIP_TEST_CONTRAST": mode}) as app:
            w = Window(app, out, record)
            if home:
                w.wait_for("打开压缩包", Access.BUTTON)
                w.shot("01-home")
                result["home"] = validate(out/"01-home.png", paper, primary)
                app.check(w.hwnd)
                win32gui.PostMessage(w.hwnd, wc.WM_SYSCOLORCHANGE, 0, 0)
                w.button("设置", Access.BUTTON)
                w.wait_for("浅色", Access.BUTTON)
                w.shot("02-settings")
            else:
                w.button("交付说明.txt", Access.ENTRY)
                w.wait_for("解压选中", Access.BUTTON)
                w.shot("03-selected")
                result["archive"] = validate(out/"03-selected.png", paper, primary)
                w.button("解压选中", Access.BUTTON)
                w.wait_for("保存到", Access.EDIT)
                w.shot("04-dialog")
                check_frame(out/"04-dialog.png", paper)
                resize(w, 734, 518)
                w.wait_for("解压", Access.BUTTON)
                w.shot("05-narrow")
                check_frame(out/"05-narrow.png", paper)
                w.key(wc.VK_ESCAPE)
                w.wait_for("交付说明.txt", Access.ENTRY)
    prefs = read_prefs(profile)
    require(prefs["theme"] == theme and prefs["material"] == "mica",
            "High contrast must never replace user preferences")
    require(sample.read_bytes() == expected and not (root/"交付说明.txt").exists(),
            "Selection or cancel modified files")
    result.update(mode=mode, saved_theme=theme, saved_material="mica", original=True)


def live(exe, root, out, result):
    profile = root / "profile"
    seed(profile, theme="light", material="mica")
    record = {}
    result["runs"] = [record]
    with private_app(exe, [], profile, record, extra_env={"QING_ZIP_TEST_CONTRAST": "cycle"}) as app:
        w = Window(app, out, record)
        w.wait_for("打开压缩包", Access.BUTTON)
        states = [("01-ink", *COLORS["ink"][1:], 1, True),
                  ("02-paper", *COLORS["paper"][1:], 1, False),
                  ("03-restored", (255, 255, 255), (40, 99, 218), 2, False)]
        for index, (name, paper, primary, material, dark) in enumerate(states):
            if index:
                app.check(w.hwnd)
                win32gui.PostMessage(w.hwnd, wc.WM_SYSCOLORCHANGE, 0, 0)
            w.shot(name, settle=.30)
            values = validate(out / (name+".png"), paper, primary)
            values.update(appearance=frame(w, 20), backdrop=frame(w, 38))
            result[name] = values
            if values["backdrop"]["hr"] == 0:
                require(values["backdrop"]["value"] == material, "Unexpected backdrop")
            if values["appearance"]["hr"] == 0:
                require(bool(values["appearance"]["value"]) == dark, "Unexpected frame color")
    settings = read_prefs(profile)
    require(settings["theme"] == "light" and settings["material"] == "mica",
            "Changing contrast colors persisted an override")
    result.update(unchanged=True)


if __name__ == "__main__":
    raise SystemExit(main({name: partial(exercise, mode=name) for name in COLORS} | {"cycle": live}))
