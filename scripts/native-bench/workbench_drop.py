"""Private Win32 target exercise. Run only with build_drop_fixture.py's disposable binary.

The message carries coordinates and a scenario ID, never a pointer or path.
The compiled-in fixture builds its own CF_HDROP under its checked profile and
uses the very IDropTarget registered by GPUI in this process on its own STA.
No system drag loop, clipboard, shell receiver, active desktop or global input.
"""
from contextlib import contextmanager
from pathlib import Path
import time

import win32api
import win32con as wc
import win32gui

from build_drop_fixture import verify
from host import environment
from workbench import Access, TEXT, archive, launch as start_window, main, require, same_archive, until
from workbench_intake import proof
from workbench_sessions import context

OPEN = "打开压缩包"
CREATE = "新建压缩包"
START = "开始压缩"
EMPTY = "将要压缩的文件和文件夹拖到这里"
BOOK = "手册.zip"
FIRST = "设计说明.txt"
FOLDER = "图纸"
CONTENTS = {"首页.txt": TEXT}
COPY, MOVE, NONE = 1, 2, 0
ENTER, OVER, LEAVE, DROP = 1, 2, 3, 4
MSG = 0x8000 + 0x576


@contextmanager
def launch(exe, args, profile, out, result):
    result["fixture"] = verify(exe)
    with start_window(exe, args, profile, out, result) as window:
        yield window


def fixtures(root):
    profile = root / "profile"
    env = environment(profile.resolve(), False, {})
    require(env["QING_ZIP_ISOLATED"] == "1" and Path(env["TEMP"]) == profile / "temp"
            and Path(env["LOCALAPPDATA"]) == profile / "local", "Missing private profile")
    inputs = profile / "inputs"
    inputs.mkdir()
    (inputs / BOOK).write_bytes(archive(CONTENTS))
    (inputs / FIRST).write_bytes(b"one ordinary document")
    (inputs / FOLDER).mkdir()
    (inputs / FOLDER / "内页.txt").write_bytes(TEXT)
    return inputs


def positions(w, name=None, role=None):
    if name:
        return w.ax.point(name, role)
    # Blank space within the home or archive content, outside toolbar buttons.
    _, _, width, height = w.app.info(w.hwnd)["client"]
    return [width * .68 / w.input.scale, height * .73 / w.input.scale]


def message(w, action, point, *, offer=COPY, expected=COPY, sample=0):
    w.app.check(w.hwnd)
    x, y = (round(v * w.input.scale) for v in point)
    _, _, width, height = win32gui.GetClientRect(w.hwnd)
    require(0 <= x < width and 0 <= y < height, "Outside owned window")
    flags = action | (offer << 8) | (sample << 16)
    lparam = win32api.MAKELONG(x, y)
    _, code = win32gui.SendMessageTimeout(w.hwnd, MSG, flags, lparam, wc.SMTO_ABORTIFHUNG, 4000)
    w.record["actions"].append(["ole", action, x, y, offer, sample, code])
    require(code == 0x500 + expected, f"Unexpected fixture result {code!r} for {action}, expected {expected}")
    time.sleep(.045)


def begin(w, files, point, **settings):
    require(all(name and "/" not in name and "\\" not in name for name in files),
            "Only generated fixture leaf names are accepted")
    (w.app.profile / "drop.txt").write_text("\n".join(files), encoding="utf8")
    message(w, ENTER, point, **settings)


def drop(w, files, name=None, role=None, *, expected=COPY):
    point = positions(w, name, role)
    begin(w, files, point)
    message(w, OVER, point)
    message(w, DROP, point, expected=expected)
    time.sleep(.08)


def restore_check(w):
    from PIL import Image
    # Compare the most common color in the same button bounds. Translate
    # UIA client coordinates into the bitmap returned by PrintWindow.
    client = win32gui.ClientToScreen(w.hwnd, (0, 0))
    origin = win32gui.GetWindowRect(w.hwnd)
    rect = w.wait_for(CREATE, Access.BUTTON).rect
    box = tuple(x + client[i % 2] - origin[i % 2] for i, x in enumerate(rect))
    colors = {}
    for stem in ("01-idle", "03-create", "04-left"):
        with Image.open(w.out / (stem + ".png")) as image:
            counts = image.crop(box).getcolors(maxcolors=image.width * image.height)
            colors[stem] = max(counts)[1]
    w.record["button_background"] = colors
    require(colors["01-idle"] != colors["03-create"], "No active-target highlight")
    require(colors["04-left"] == colors["01-idle"], "Button retained pointer state after leave")


def hover_and_exit(exe, root, out, result):
    inputs = fixtures(root)
    before = proof(inputs / BOOK)
    with launch(exe, [], inputs.parent, out, result) as w:
        first = positions(w, OPEN, Access.BUTTON)
        second = positions(w, CREATE, Access.BUTTON)
        w.shot("01-idle")
        begin(w, [BOOK], first)
        w.shot("02-open")
        message(w, OVER, second)
        w.shot("03-create")
        message(w, LEAVE, second, expected=NONE)
        w.shot("04-left")
        restore_check(w)
        w.wait_for(CREATE, Access.BUTTON)
        w.absent(START)
        begin(w, [BOOK], first)
        w.key(wc.VK_ESCAPE)
        message(w, DROP, first, expected=NONE)
        w.wait_for(CREATE, Access.BUTTON)
        w.absent("首页.txt")
        w.shot("05-escape")
        # Enter with both copy and move supported. Only copy is returned.
        begin(w, [BOOK], first, offer=COPY | MOVE)
        message(w, OVER, first, offer=COPY | MOVE)
        message(w, DROP, first, offer=COPY | MOVE)
        w.wait_for("首页.txt", Access.ENTRY)
        w.shot("06-opened")
    require(proof(inputs / BOOK) == before, "Open changed source")
    result.update(source_unchanged=True, accepted_effect="copy")


def denied(exe, root, out, result):
    inputs = fixtures(root)
    before = proof(inputs / BOOK)
    with launch(exe, [], inputs.parent, out, result) as w:
        point = positions(w, OPEN, Access.BUTTON)
        # The malformed group has a valid first path and one in-memory
        # undecodable suffix. No invalid path is ever created on disk.
        for kind in (1, 2, 3, 4):
            begin(w, [BOOK], point, expected=NONE, sample=kind)
            message(w, OVER, point, expected=NONE)
            message(w, DROP, point, expected=NONE)
            w.wait_for(OPEN, Access.BUTTON)
            w.absent("首页.txt")
        begin(w, [BOOK], point, offer=MOVE, expected=NONE)
        message(w, OVER, point, offer=MOVE, expected=NONE)
        message(w, DROP, point, offer=MOVE, expected=NONE)
        begin(w, [BOOK], point)
        message(w, DROP, point, offer=MOVE, expected=NONE)
        w.wait_for(OPEN, Access.BUTTON)
        w.absent("首页.txt")
        w.shot("01-rejected")
        drop(w, [BOOK], CREATE, Access.BUTTON)
        w.wait_for(START)
        w.wait_for("文件  " + BOOK)
        w.shot("02-recovered")
        w.key(wc.VK_ESCAPE)
    require(proof(inputs / BOOK) == before, "Refused source changed")
    result.update(groups_rejected=6, retained_selection=False)


def form_targets(exe, root, out, result):
    inputs = fixtures(root)
    dest = inputs / "输出"
    dest.mkdir()
    before = [proof(inputs / FIRST), proof(inputs / FOLDER / "内页.txt")]
    with launch(exe, [], inputs.parent, out, result) as w:
        w.button(CREATE, Access.BUTTON)
        point = positions(w, EMPTY)
        begin(w, [FIRST], point)
        w.key(wc.VK_ESCAPE)
        message(w, DROP, point, expected=NONE)
        w.wait_for(EMPTY)
        w.shot("01-cancel-gesture")
        drop(w, [FIRST, FOLDER, FIRST], EMPTY)
        w.wait_for("文件  " + FIRST)
        folder = "文件夹  " + FOLDER
        w.wait_for(folder)
        w.shot("02-types")
        drop(w, [FOLDER, FIRST], folder)
        require(sum(i.name in ("文件  " + FIRST, folder) for i in w.ax.snapshot()) == 2,
                "Repeated drop changed source count")
        drop(w, [FIRST], "保存位置", Access.EDIT)
        w.wait_for("请拖入可访问的文件夹。")
        w.shot("03-wrong-type")
        # Folder type is checked asynchronously. A structural rejection like
        # two destinations is already known when IDropTarget::Drop returns.
        drop(w, [FOLDER, "输出"], "保存位置", Access.EDIT, expected=NONE)
        w.wait_for("此处一次只能放入一个文件或目录。")
        w.shot("04-many")
        drop(w, ["输出"], "保存位置", Access.EDIT)
        w.shot("05-valid-folder")
        w.button(START, Access.BUTTON)
        until(lambda: len(list(dest.glob("*.zip"))) == 1, "Output directory selection")
        output = next(dest.glob("*.zip"))
        expected = {FIRST: (inputs / FIRST).read_bytes(), FOLDER + "/内页.txt": TEXT}
        until(lambda: same_archive(output, expected), "Expected unique files")
        w.shot("06-created")
    require([proof(inputs / FIRST), proof(inputs / FOLDER / "内页.txt")] == before,
            "Changed source")
    result.update(entries=2, output=output.name, exact_names_and_bytes=True)


def mixed_home(exe, root, out, result):
    inputs = fixtures(root)
    nested = "套件.zip"
    (inputs / nested).write_bytes(archive({"内部.zip": archive(CONTENTS)}))
    original = [proof(inputs / item) for item in (FIRST, BOOK, nested)]
    with launch(exe, [], inputs.parent, out, result) as w:
        w.wait_for(OPEN, Access.BUTTON)
        drop(w, [FIRST, BOOK, nested])
        w.wait_for("全部一起压缩")
        w.wait_for("压缩    " + FIRST)
        w.wait_for("打开    " + BOOK)
        w.wait_for("深度解压    " + nested)
        w.shot("01-routing")
        require_private_copy(exe)
        w.button("复制诊断")
        w.wait_for("已复制诊断")
        w.shot("01b-diagnostic")
        w.button("跳过")
        w.wait_for("跳过    " + FIRST)
        w.button("尝试打开")
        w.wait_for("打开    " + FIRST)
        w.button("全部一起压缩")
        for name in (FIRST, BOOK, nested):
            w.wait_for("文件  " + name)
        w.absent("已复制诊断")
        w.shot("02-all")
        # A diagnostic is multiline text, never a file offer or a path list.
        # Its internal absolute paths must not be silently accepted as inputs.
        w.button("粘贴文件", Access.BUTTON)
        w.wait_for("路径含无效字符或不完整，未添加这批文件。")
        w.wait_for("共 3 项")
        w.shot("02b-text-not-files")
        w.key(wc.VK_ESCAPE)
        w.wait_for(OPEN, Access.BUTTON)
        drop(w, [BOOK])
        w.wait_for("首页.txt", Access.ENTRY)
        w.shot("03-reused")
    require(original == [proof(inputs / item) for item in (FIRST, BOOK, nested)], "Sources changed")
    result.update(modes=["create","open","deep"], changed_individual=True, all_source_count=3,
                  diagnostic_as_paths_rejected=True)


def append_home(exe, root, out, result):
    inputs = fixtures(root)
    extra = "追加.zip"
    (inputs / extra).write_bytes(archive({"额外.txt": TEXT}))
    sources = [FIRST, BOOK, extra, FOLDER + "/内页.txt"]
    before = [proof(inputs / name) for name in sources]
    with launch(exe, [], inputs.parent, out, result) as w:
        w.wait_for(OPEN, Access.BUTTON)
        drop(w, [FIRST, BOOK])
        w.button("跳过")
        skipped = "跳过    " + FIRST
        w.wait_for(skipped)
        drop(w, [extra], skipped)
        w.wait_for("打开    " + extra)
        w.absent("额外.txt")
        drop(w, [FIRST, FOLDER, BOOK, FOLDER, extra], skipped)
        w.wait_for("压缩    " + FOLDER)
        drop(w, [BOOK, FIRST], skipped)
        w.wait_for("这些来源已在清单中，未重复添加。")
        expected = [skipped, "打开    " + BOOK, "打开    " + extra, "压缩    " + FOLDER]
        actual = [n.name for n in w.ax.snapshot() if n.name in expected]
        require(actual == expected, "Lost action, order or deduplication on append")
        w.shot("01-appended")
        w.button("全部一起压缩")
        w.wait_for("共 4 项")
        for name in (FIRST, BOOK, extra):
            w.wait_for("文件  " + name)
        w.shot("02-all")
    require(before == [proof(inputs / name) for name in sources], "Changed original")
    result.update(ordered=expected, preserved_decision=True, exact_sources=4)


def paste_append(exe, root, out, result):
    require_private_copy(exe)
    inputs = fixtures(root)
    profile = inputs.parent
    before = [proof(inputs / name) for name in (FIRST, BOOK)]
    with launch(exe, [inputs / BOOK], profile, out, result) as w:
        w.button("首页.txt", Access.ENTRY)
        w.button("复制", Access.BUTTON)
        w.wait_for("已复制选中的文件")
        drop(w, [FIRST, BOOK])
        w.button("智能识别并打开")
        w.button("跳过")
        w.wait_for("跳过    " + FIRST)
        w.button("粘贴文件", Access.BUTTON)
        w.wait_for("压缩    首页.txt")
        w.button("粘贴文件", Access.BUTTON)
        w.wait_for("这些来源已在清单中，未重复添加。")
        w.wait_for("跳过    " + FIRST)
        w.shot("01-append")
        w.button("继续", Access.BUTTON)
        w.wait_for("共 1 项")
        w.wait_for("文件  首页.txt")
        w.absent("文件  " + FIRST)
        w.shot("02-only-new")
        w.key(wc.VK_ESCAPE)
        w.wait_for("首页.txt", Access.ENTRY)
        w.absent("新建压缩包")
    require(before == [proof(inputs / name) for name in (FIRST, BOOK)], "Changed original")
    require(not staged(profile), "Left a private clipboard copy behind")
    result.update(private_clipboard=True, skip_honored=True, exact_sources=1)


def cancel_append(exe, root, out, result):
    inputs = fixtures(root)
    body = archive({"已取消.txt": TEXT})
    batch = [f"later-{i:03}.zip" for i in range(160)]
    for name in batch:
        (inputs / name).write_bytes(body)
    with launch(exe, [], inputs.parent, out, result) as w:
        w.wait_for(OPEN, Access.BUTTON)
        drop(w, [FIRST, BOOK])
        w.button("跳过")
        w.wait_for("跳过    " + FIRST)
        point = positions(w, "跳过    " + FIRST)
        begin(w, batch, point)
        message(w, DROP, point)
        w.ax.find("正在识别追加的文件", timeout=.8)
        drop(w, [FOLDER], "正在识别追加的文件", expected=NONE)
        w.wait_for("正在处理，未添加这批文件。请稍后再拖入。")
        w.key(wc.VK_ESCAPE)
        w.wait_for("跳过    " + FIRST)
        w.wait_for("打开    " + BOOK)
        w.absent("压缩    " + FOLDER)
        time.sleep(.8)
        w.absent("打开    " + batch[0])
        w.shot("01-kept")
        w.button("全部一起压缩")
        w.wait_for("共 2 项")
        w.shot("02-original")
    require(all((inputs / name).read_bytes() == body for name in batch), "Changed cancelled batch")
    result.update(cancelled=len(batch), busy_rejected=True, original_count=2)


def active_archive(exe, root, out, result):
    inputs = fixtures(root)
    original = proof(inputs / BOOK)
    source = proof(inputs / FIRST)
    with launch(exe, [inputs / BOOK], inputs.parent, out, result) as w:
        w.wait_for("首页.txt", Access.ENTRY)
        drop(w, [FIRST])
        w.wait_for("智能识别并打开")
        w.shot("01-options")
        w.button("创建新的压缩包")
        w.wait_for(START)
        w.wait_for("文件  " + FIRST)
        w.key(wc.VK_ESCAPE)
        require(proof(inputs / BOOK) == original, "Unconfirmed work changed archive")
        drop(w, [FIRST])
        w.button("添加到 " + BOOK, Access.BUTTON)
        w.wait_for("文件  " + FIRST)
        w.wait_for("添加", Access.BUTTON)
        w.shot("02-add")
        require(proof(inputs / BOOK) == original, "Opening Add changed archive")
        w.button("添加", Access.BUTTON)
        w.wait_for(FIRST, Access.ENTRY)
        expected = {**CONTENTS, FIRST: (inputs / FIRST).read_bytes()}
        same_archive(inputs / BOOK, expected)
        w.shot("03-refreshed")
    require(proof(inputs / FIRST) == source, "Add changed source")
    result.update(updated_only_after_confirmation=True, exact_names_and_bytes=True)


def recovery_family(exe, root, out, result):
    inputs = fixtures(root)
    files = ["设计.part1.rev", "设计.part2.REV", "样稿.part1.rev"]
    for name in files:
        (inputs / name).write_bytes(TEXT)
    before = [proof(inputs / f) for f in files]
    with launch(exe, [], inputs.parent, out, result) as w:
        w.wait_for(OPEN, Access.BUTTON)
        drop(w, files[:2])
        w.wait_for("开始恢复", Access.BUTTON)
        w.shot("01-family")
        w.key(wc.VK_ESCAPE)
        w.wait_for(OPEN, Access.BUTTON)
        drop(w, files)
        w.wait_for("全部一起压缩")
        w.absent("开始恢复")
        w.shot("02-separate")
        w.key(wc.VK_ESCAPE)
    require(before == [proof(inputs / f) for f in files], "Recovery review changed input")
    result.update(same_family=True, mixed_review=True, recoveries_started=0)


def open_field(exe, root, out, result):
    inputs = fixtures(root)
    original = proof(inputs / BOOK)
    with launch(exe, [], inputs.parent, out, result) as w:
        w.button("从路径打开", Access.BUTTON)
        drop(w, [FOLDER], "文件", Access.EDIT)
        w.wait_for("请拖入可访问的普通文件。")
        w.shot("01-folder")
        drop(w, [BOOK], "文件", Access.EDIT)
        w.absent("请拖入可访问的普通文件。")
        w.shot("02-file")
        w.button("打开", Access.BUTTON)
        w.wait_for("首页.txt", Access.ENTRY)
        w.shot("03-list")
    require(proof(inputs / BOOK) == original, "Path field mutated source")
    result.update(folder_rejected=True, file_accepted=True)


def cancel_intake(exe, root, out, result):
    inputs = fixtures(root)
    body = archive({"已取消.txt": b"old"})
    names = [f"project-{i:03}.zip" for i in range(160)]
    for name in names:
        (inputs / name).write_bytes(body)
    with launch(exe, [], inputs.parent, out, result) as w:
        w.wait_for(OPEN, Access.BUTTON)
        w.shot("01-empty")
        point = positions(w)
        begin(w, names, point)
        message(w, DROP, point)
        w.ax.find("正在识别文件", timeout=.8)
        w.shot("02-pending", settle=0)
        w.key(wc.VK_ESCAPE)
        w.wait_for(OPEN, Access.BUTTON)
        drop(w, [BOOK])
        w.wait_for("首页.txt", Access.ENTRY)
        time.sleep(.8)
        w.wait_for("首页.txt", Access.ENTRY)
        w.absent("已取消.txt")
        w.shot("03-different-source")
    require(all((inputs / name).read_bytes() == body for name in names), "Cancelled sources changed")
    result.update(cancelled_while_inspecting=True, candidates=len(names), replacement_list_only=True)


def activation_notice(exe, root, out, result):
    """Synthetic activation notices only, confined to one private HWND."""
    inputs = fixtures(root)
    original = proof(inputs / BOOK)
    with launch(exe, [], inputs.parent, out, result) as w:
        w.wait_for(OPEN, Access.BUTTON)

        def activation(value):
            w.app.check(w.hwnd)
            win32gui.PostMessage(w.hwnd, wc.WM_ACTIVATE, value, 0)
            w.record["actions"].append(["notice", value])
            time.sleep(.12)

        activation(wc.WA_ACTIVE)
        point = positions(w, CREATE, Access.BUTTON)
        begin(w, [BOOK], point)
        w.shot("01-pending")
        activation(wc.WA_INACTIVE)
        w.shot("02-inactive")
        message(w, DROP, point, expected=NONE)
        w.absent(START)
        activation(wc.WA_ACTIVE)
        drop(w, [BOOK], OPEN, Access.BUTTON)
        w.wait_for("首页.txt", Access.ENTRY)
        w.shot("03-ready")
    require(proof(inputs / BOOK) == original, "Activation notice changed source")
    result.update(activation_messages_only=True, cancelled=True)


def require_private_copy(exe):
    binary = exe.read_bytes()
    # Refuse all older builds, including earlier disposable drag-only fixtures.
    for marker in ("隔离模式无法访问系统剪贴板。", "未完整导出选区，剪贴板未更改。", "粘贴文件"):
        require(marker.encode("utf8") in binary, "Private application clipboard guard missing")


def staged(profile):
    return list((profile / "temp").glob("qing-zip-drag-*"))


def private_copy(exe, root, out, result):
    require_private_copy(exe)
    inputs = fixtures(root)
    profile = inputs.parent
    before = proof(inputs / BOOK)
    target = inputs / "复制结果"
    target.mkdir()
    with launch(exe, [inputs / BOOK], profile, out, result) as w:
        w.button("首页.txt", Access.ENTRY)
        w.button("复制", Access.BUTTON)
        w.wait_for("已复制选中的文件")
        w.shot("01-copied")
        stage, = staged(profile)
        require((stage / "首页.txt").read_bytes() == TEXT, "Unexpected staged file")
        w.button("新建", Access.BUTTON)
        w.button("粘贴文件", Access.BUTTON)
        w.wait_for("文件  首页.txt", Access.ENTRY)
        w.absent("已复制选中的文件")
        w.button("粘贴文件", Access.BUTTON)
        w.wait_for("共 1 项")
        w.shot("02-unique")
        w.button(START, Access.BUTTON)
        w.wait_for("请先选择保存位置，临时文件夹会在使用后清理。")
        require(not list(stage.glob("*.zip")), "Created output inside a disposable selection")
        w.shot("02b-needs-location")
        drop(w, ["复制结果"], "保存位置", Access.EDIT)
        w.button(START, Access.BUTTON)
        until(lambda: len(list(target.glob("*.zip"))) == 1, "Missing ZIP from pasted source")
        output, = list(target.glob("*.zip"))
        until(lambda: same_archive(output, CONTENTS), "Pasted file differs")
        w.shot("03-repacked")
    require(proof(inputs / BOOK) == before, "Copy changed original archive")
    require(not staged(profile), "Abandoned private clipboard after close")
    same_archive(output, CONTENTS)
    result.update(private_offer=True, duplicate_paste_kept_one=True,
                  temporary_output_rejected=True, output_verified_after_exit=True,
                  bytes_and_crc_verified=True)


def private_path(exe, root, out, result):
    require_private_copy(exe)
    inputs = fixtures(root)
    profile = inputs.parent
    original = proof(inputs / BOOK)
    with launch(exe, [inputs / BOOK], profile, out, result) as w:
        context(w, "首页.txt", Access.ENTRY)
        w.button("复制文件", Access.MENU)
        w.wait_for("已复制选中的文件")
        require(len(staged(profile)) == 1, "Missing isolated file offer")
        context(w, "首页.txt", Access.ENTRY)
        w.button("复制路径", Access.MENU)
        w.wait_for("已复制包内路径")
        until(lambda: not staged(profile), "Replacing a file offer did not release its contents")
        w.button("新建", Access.BUTTON)
        w.button("粘贴文件", Access.BUTTON)
        w.wait_for("路径含无效字符或不完整，未添加这批文件。")
        w.wait_for("共 0 项")
        w.shot("01-relative-name")
        w.key(wc.VK_ESCAPE)
    require(proof(inputs / BOOK) == original, "Copy path modified the archive")
    result.update(relative_name_rejected=True, previous_file_offer_released=True)


def private_failed(exe, root, out, result):
    require_private_copy(exe)
    inputs = fixtures(root)
    profile = inputs.parent
    changed = archive({"首页.txt": b"new revision of the source", "second": TEXT})
    with launch(exe, [inputs / BOOK], profile, out, result) as w:
        w.button("首页.txt", Access.ENTRY)
        w.button("复制", Access.BUTTON)
        w.wait_for("已复制选中的文件")
        stage, = staged(profile)
        (inputs / BOOK).write_bytes(changed)
        w.button("复制", Access.BUTTON)
        w.wait_for("压缩包已变化或无法确认版本。请刷新后重新选择。")
        w.wait_for("原包  已保留")
        w.shot("01-refused")
        w.key(wc.VK_ESCAPE)
        w.button("新建", Access.BUTTON)
        w.button("粘贴文件", Access.BUTTON)
        w.wait_for("文件  首页.txt", Access.ENTRY)
        w.shot("02-still-original")
        until(lambda: staged(profile) == [stage], "Failed copy leaked a temporary selection")
        require((stage / "首页.txt").read_bytes() == TEXT, "Failed copy replaced previous bytes")
        w.key(wc.VK_ESCAPE)
    require((inputs / BOOK).read_bytes() == changed, "Intervening change was lost")
    require(not staged(profile), "Abandoned private clipboard after close")
    result.update(intervening_change_retained=True, prior_selection_intact=True)


CASES = {f.__name__: f for f in (hover_and_exit, denied, form_targets, mixed_home,
                                 active_archive, recovery_family, open_field, cancel_intake,
                                 append_home, cancel_append, paste_append,
                                 activation_notice, private_copy, private_path, private_failed)}

if __name__ == "__main__":
    raise SystemExit(main(CASES))
