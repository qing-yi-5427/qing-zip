"""Check format-dependent controls on isolated native creation sheets.

Only write_tgz and write_zipx should create archives. No credential input,
ValuePattern read, editor, clipboard, SFX execution or external decoder.
"""
from __future__ import annotations

from contextlib import contextmanager
from functools import partial
import os
import tarfile
import zipfile

import win32con as wc

from creation_controls import begin, choose, choices, click, current, number, read_prefs, seed, settings
from host import digest
from workbench import Access, ROOT, TEXT, cached_observation, launch, main, require, until
from workbench_created import CHECK, CHECKBOX, receipt
from workbench_formats import SUFFIXES
from workbench_many_results import put, stamps
from workbench_options import ALL_FORMATS, FORMATS, LEVELS
from workbench_presets import PARAMETERS, save


# Expectations are explicit. Do not infer availability from the controls found.
GROUPS = {
    "archives": ("ZIP", "7Z", "ZIPX", "SFX"),
    "tar": ("TAR", "TGZ", "TBZ2", "TXZ", "TZST"),
    "streams": ("GZIP", "BZIP2", "XZ"),
    "raw": ("ZSTD", "BROTLI", "LZ4", "LZ5", "LIZARD"),
    "other": ("WIM", "ISO", "LZH"),
}
VOLUME = {"ZIP", "7Z", "ZIPX", "SFX", "TAR", "GZIP", "BZIP2", "XZ", "WIM"}
ALIAS = {"ZIP", "7Z", "SFX", *GROUPS["tar"]}
SEVEN = {"7Z", "SFX"}
TIMED = {"ZIP", *SEVEN}
TIMES = ("修改时间", "创建时间", "访问时间", "压缩包时间")
AES = ["AES256", "AES192", "AES128"]
ALGORITHMS = {"ZIP": [*AES, "ZipCrypto"], "ZIPX": AES, "7Z": ["AES256"], "SFX": ["AES256"]}
NAME = "controls.txt"
ALIAS_LABEL = "编辑包内名称  ·  " + NAME
BLOCK = "固实块上限"
WORD = "字长或阶数"
PRESERVE = "保留来源访问时间"
UNIT = "分卷大小单位 MiB"
SECRET = ("密码", "确认密码")
COMBOS = {"格式", "压缩级别", "方法", "字典大小", "固实压缩", BLOCK, "加密方式", *TIMES}
EDITS = {"文件名", "分卷大小", "线程数", WORD, *SECRET}
BOXES = {"设置密码", "显示密码", "加密文件名", PRESERVE, CHECK, "每个来源单独压缩"}
TRACKED = COMBOS | EDITS | BOXES | {UNIT, ALIAS_LABEL}
PAYLOAD = TEXT * 3


def expected(fmt, method, *, encrypted, solid, separate):
    fields = {"格式", CHECK, "每个来源单独压缩"}
    storing = method in ("Copy", "Store")
    if not separate:
        fields.add("文件名")
        if fmt in ALIAS:
            fields.add(ALIAS_LABEL)
    if fmt not in ("TAR", "ISO"):
        fields.add("压缩级别")
    if fmt not in ("ISO", "LZH", "ZIPX"):
        fields.add("线程数")
    if fmt in VOLUME:
        fields.update(("分卷大小", UNIT))
    if fmt in FORMATS:
        fields.add("方法")
    if fmt in TIMED:
        fields.update((*TIMES, PRESERVE))
        if method in ("自动", "Deflate", "Deflate64", "LZMA", "LZMA2", "PPMd"):
            fields.add(WORD)
    if fmt in SEVEN:
        fields.add("固实压缩")
        if method in ("自动", "LZMA", "LZMA2"):
            fields.add("字典大小")
        if solid != "禁用" and not storing:
            fields.add(BLOCK)
    if fmt in ALGORITHMS or encrypted:
        fields.add("设置密码")
    if encrypted and fmt in ALGORITHMS:
        fields.update((*SECRET, "显示密码", "加密方式"))
        if fmt in SEVEN:
            fields.add("加密文件名")
    return fields


@cached_observation
def states(w):
    # Query only public toggle and password metadata, never field contents.
    ax = w.ax
    ax.app.check(ax.hwnd)
    api = ax.api
    toggle = getattr(api, "UIA_ToggleToggleStatePropertyId", 30086)
    protected = getattr(api, "UIA_IsPasswordPropertyId", 30019)
    query = ax.client.CreateCacheRequest()
    for key in (api.UIA_ProcessIdPropertyId, api.UIA_NamePropertyId,
                api.UIA_ControlTypePropertyId, toggle, protected):
        query.AddProperty(key)
    items = ax.root.FindAllBuildCache(api.TreeScope_Children, ax.filter, query)
    values = {}
    for index in range(items.Length):
        node = items.GetElement(index)
        name = node.CachedName
        if node.CachedProcessId != ax.app.pid or name not in BOXES | set(SECRET):
            continue
        require(name not in values, f"Duplicate field {name}")
        if name in SECRET:
            require(node.CachedControlType == Access.EDIT and node.GetCachedPropertyValue(protected),
                    f"Unprotected empty field: {name}")
            values[name] = "protected"
        else:
            state = node.GetCachedPropertyValue(toggle)
            require(node.CachedControlType == CHECKBOX and state in (0, 1),
                    f"Invalid checkbox metadata for {name}")
            values[name] = bool(state)
    return values


def inspect(w, result, fmt, method="自动", *, encrypted=False, solid="自动", separate=False,
            verify=True):
    required = expected(fmt, method, encrypted=encrypted, solid=solid, separate=separate)
    entry = dict(format=fmt, method=method, encrypted=encrypted, solid=solid, separate=separate)
    result.setdefault("inventory", []).append(entry)

    def matches():
        items = w.ax.snapshot()
        found = {}
        for label in TRACKED:
            controls = [item for item in items if
                        (item.name.startswith(label + " ") if label in COMBOS else item.name == label)]
            if not controls:
                continue
            require(len(controls) == 1, f"Ambiguous UIA control {label}")
            item = controls[0]
            role = (Access.EDIT if label in EDITS else CHECKBOX if label in BOXES else
                    Access.BUTTON if label == ALIAS_LABEL else None)
            require(role is None or item.role == role, f"Incorrect role for {label}")
            require(item.enabled is True or label == UNIT, f"Unexpected disabled control {label}")
            found[label] = item.name[len(label)+1:].split()[0] if label in COMBOS else True
        entry.update(present=found, missing=sorted(required - set(found)),
                     unexpected=sorted(set(found) - required))
        return (set(found) == required and found.get("格式") == fmt
                and found.get("方法", "自动") == method and found.get("固实压缩", "自动") == solid)

    until(matches, f"Incorrect creation controls for {fmt}/{method}, see inventory", timeout=3)
    values = states(w)
    entry["states"] = values
    require(set(values) == required & (BOXES | set(SECRET)), "Incomplete UIA metadata")
    require(values.get("设置密码", False) == encrypted and not values.get("显示密码", False)
            and values["每个来源单独压缩"] == separate and values[CHECK] is verify,
            "Unexpected toggle state")
    return entry


def toggle(w, label, value):
    require(states(w).get(label) is not value, f"{label} already set")
    click(w, label, CHECKBOX)
    until(lambda: states(w).get(label) is value, f"Could not change {label}", timeout=3)


def switch(w, fmt):
    if current(w, "格式") != fmt:
        choose(w, "格式", fmt)


def matrix(w, result, group):
    for fmt in GROUPS[group]:
        switch(w, fmt)
        row = inspect(w, result, fmt)
        if "压缩级别" in row["present"]:
            levels = [int(value) for value in choices(w, "压缩级别")]
            require(levels == LEVELS.get(fmt, [0, 1, 5, 9]), f"Wrong {fmt} levels: {levels}")
            row["levels"] = levels
        if fmt in FORMATS:
            row["methods"] = choices(w, "方法")
            require(row["methods"] == FORMATS[fmt], f"Wrong {fmt} methods")
        w.shot("format-" + fmt.lower())
        if fmt in ALGORITHMS:
            toggle(w, "设置密码", True)
            fields = inspect(w, result, fmt, encrypted=True)
            fields["algorithms"] = choices(w, "加密方式")
            require(fields["algorithms"] == ALGORITHMS[fmt], f"Wrong {fmt} encryption choices")
            require(fields["states"].get("加密文件名", False) == (fmt in SEVEN),
                    "Wrong header-encryption default")
            w.shot("fields-" + fmt.lower())
            toggle(w, "设置密码", False)
            inspect(w, result, fmt)


def method_rules(w, result):
    # Exercise both value-dependent availability and Store/Copy coupling.
    switch(w, "7Z")
    require(choices(w, "字典大小") == ["自动", "1", "4", "16", "32", "64", "128", "256"],
            "Unexpected dictionary choices")
    require(choices(w, BLOCK) == ["自动", "1", "16", "64", "256", "1024", "4096"],
            "Unexpected block choices")
    choose(w, BLOCK, 16)
    choose(w, "固实压缩", "禁用")
    inspect(w, result, "7Z", solid="禁用")
    w.shot("solid-off")
    choose(w, "固实压缩", "自动")
    inspect(w, result, "7Z")
    toggle(w, "每个来源单独压缩", True)
    inspect(w, result, "7Z", separate=True)
    toggle(w, "每个来源单独压缩", False)
    inspect(w, result, "7Z")
    for fmt in ("7Z", "SFX", "ZIP", "ZIPX"):
        switch(w, fmt)
        for method in FORMATS[fmt][1:]:
            choose(w, "方法", method)
            row = inspect(w, result, fmt, method)
            level = int(row["present"]["压缩级别"])
            require((level == 0) == (method in ("Store", "Copy")),
                    f"Level and method disagree for {fmt}/{method}")
            if method.upper() in LEVELS:
                levels = [int(n) for n in choices(w, "压缩级别")]
                require(levels == LEVELS[method.upper()], f"Incorrect {method} levels")
                row["levels"] = levels
        choose(w, "压缩级别", 0)
        inspect(w, result, fmt, "Copy" if fmt in SEVEN else "Store")
        w.shot("store-" + fmt.lower())
        choose(w, "压缩级别", 5)
        inspect(w, result, fmt)


def preset(profile):
    found = []

    def written():
        records = read_prefs(profile).get("profiles", [])
        if len(records) == 1 and records[0]["name"] == "daily":
            found[:] = records
            return True
        return False

    until(written, "Expected one saved preset")
    require(set(found[0]["parameters"]) == PARAMETERS, "Preset schema changed")
    return found[0]


def word_switch(w, result, profile, valid):
    switch(w, "7Z")
    choose(w, "方法", "PPMd")
    order = "16" if valid else "32"
    number(w, WORD, order)
    switch(w, "ZIP")
    if not valid:
        w.wait_for("字长或阶数超出新格式的范围，已改为自动。")
    inspect(w, result, "ZIP", "PPMd")
    w.shot("word-after-format")
    save(w)
    saved = preset(profile)
    params = saved["parameters"]
    result.update(entered=order, persisted=params["oa-word-size"])
    require(saved["format"] == "zip" and params["method"] == "PPMd"
            and params["oa-word-size"] == (order if valid else ""),
            "Format change lost an allowed PPMd order or retained an invalid one")


def configure_seven(w, result, *, persist=False):
    switch(w, "7Z")
    choose(w, "方法", "LZMA2")
    choose(w, "字典大小", 16)
    choose(w, "固实压缩", "启用")
    choose(w, BLOCK, 16)
    choose(w, "修改时间", "不保存")
    choose(w, "创建时间", "保存")
    choose(w, "访问时间", "保存")
    choose(w, "压缩包时间", "取来源中的最新时间")
    if persist:
        # Only the preset-only case changes this toggle. It never submits.
        toggle(w, PRESERVE, True)
    number(w, WORD, 32)
    number(w, "线程数", 2)
    number(w, "分卷大小", 1)
    row = inspect(w, result, "7Z", "LZMA2", solid="启用")
    require(row["present"][BLOCK] == "16" and row["present"]["字典大小"] == "16"
            and row["states"][PRESERVE] == persist, "Could not set up the original options")
    w.shot("01-original-options")


def preset_iso(w, result, profile):
    configure_seven(w, result, persist=True)
    switch(w, "ISO")
    inspect(w, result, "ISO")
    w.shot("02-inactive")
    save(w)
    saved = preset(profile)
    require(saved["format"] == "iso", "Preset format changed")
    result.update(saved=saved)


def reload_iso(w, result):
    choose(w, "套用预设", "daily")
    click(w, "应用当前预设", Access.BUTTON)
    w.button("应用", Access.BUTTON)
    w.wait_for("格式 ISO   ·   .iso")
    inspect(w, result, "ISO")
    switch(w, "7Z")
    row = inspect(w, result, "7Z")
    w.shot("03-reopened")
    saved = result["saved"]
    for key, value in saved["parameters"].items():
        if key == "oa-test-after":
            require(value is True, "Active integrity setting lost")
        elif key == "oa-preserve-atime":
            require(value is False, "Dormant access-time preservation saved")
        else:
            require(value == "", f"Dormant {key} leaked into the ISO preset")
    require(saved["level"] is None, "Unsupported ISO level saved")
    require(all(row["present"][label] == "默认" for label in TIMES)
            and not row["states"][PRESERVE]
            and row["present"]["字典大小"] == row["present"][BLOCK] == "自动",
            "A different process reactivated a hidden ISO option")


def legacy_iso():
    # A synthetic older preset can carry values which ISO never consumed.
    # Use malformed word text, not a parseable number which a later format
    # switch could independently normalize and thereby mask a load failure.
    params = {"method": "", "qa-volume": "0", "qa-threads": "257", "oa-word-size": "12x",
              "oa-dictionary": "256", "oa-solid": "true", "oa-solid-block": "4096",
              "oa-store-mtime": "false", "oa-store-ctime": "true", "oa-store-atime": "true",
              "oa-archive-time": "latest", "oa-preserve-atime": True, "oa-test-after": False}
    require(set(params) == PARAMETERS, "Incomplete synthetic legacy preset")
    return dict(name="legacy", format="iso", level=9, levelVersion=2, parameters=params)


def apply_legacy(w, result, profile):
    choose(w, "套用预设", "legacy")
    click(w, "应用当前预设", Access.BUTTON)
    w.button("应用", Access.BUTTON)
    w.wait_for("格式 ISO   ·   .iso")
    inspect(w, result, "ISO", verify=False)
    w.shot("01-applied")
    switch(w, "7Z")
    row = inspect(w, result, "7Z", verify=False)
    require(row["present"]["压缩级别"] == "5"
            and all(row["present"][label] == "默认" for label in TIMES)
            and not row["states"][PRESERVE]
            and row["present"]["字典大小"] == row["present"][BLOCK] == "自动",
            "The dormant legacy parameters became active")
    w.shot("02-seven")
    # The save prompt is only reached if all active numbers are valid. Cancel
    # before entering a name or publishing anything, then check disk identity.
    click(w, "保存为预设…", Access.BUTTON)
    w.wait_for("预设名称", Access.EDIT)
    w.button("取消", Access.BUTTON)
    w.wait_for("开始压缩", Access.BUTTON)
    inspect(w, result, "7Z", verify=False)
    require(stamps([settings(profile)]) == result["settings_before"],
            "Applying a preset or cancelling a save rewrote settings")
    result.update(legacy_numbers_accepted=True, integrity_choice_preserved=True)


def empty_password(w, result):
    toggle(w, "设置密码", True)
    inspect(w, result, "ZIP", encrypted=True)
    choose(w, "加密方式", "ZipCrypto")
    switch(w, "ZIPX")
    row = inspect(w, result, "ZIPX", encrypted=True)
    require(row["present"]["加密方式"] == "AES256", "Unsupported ZipCrypto retained")
    switch(w, "TAR")
    warning = "当前格式不支持加密。请更换格式，或取消设置密码。"
    w.wait_for(warning)
    inspect(w, result, "TAR", encrypted=True)
    w.button("开始压缩", Access.BUTTON)
    reason = "此格式不支持选定的加密方式。请更换格式或明确取消设置密码。"
    w.wait_for(reason)
    inspect(w, result, "TAR", encrypted=True)
    w.shot("01-refused")
    result.update(refused=reason)
    # TAR only shows the existing encryption intent until it is withdrawn.
    # After that the control itself must disappear along with the warnings.
    click(w, "设置密码", CHECKBOX)
    w.absent("设置密码")
    w.absent(warning)
    w.absent(reason)
    inspect(w, result, "TAR")
    switch(w, "ZIP")
    inspect(w, result, "ZIP")
    w.shot("02-cancelled")


def invalid_before_switch(w, result, label, old, value, lower, upper):
    number(w, label, value, previous=old)
    click(w, "保存为预设…", Access.BUTTON)
    expected = f"请为{label}输入 {lower} 到 {upper} 之间的整数。"
    w.wait_for(expected)
    require(w.wait_for(label, Access.EDIT).focus, "Invalid active field not focused")
    w.absent("预设名称")
    result.setdefault("rejected_before_switch", []).append(dict(label=label, value=value,
                                                                 message=expected))


def write(w, result, source, fmt):
    configure_seven(w, result)
    # Each invalid value would block submission if still active. Leave the
    # other formats' supported parameters legal. No credentials are set.
    invalid_before_switch(w, result, WORD, "32", "274", 5, 273)
    if fmt == "TGZ":
        invalid_before_switch(w, result, "分卷大小", "1", "8589934592", 1, 8589934591)
    else:
        number(w, "分卷大小", "", previous="1")
        invalid_before_switch(w, result, "线程数", "2", "257", 1, 256)
    switch(w, fmt)
    inspect(w, result, fmt)
    if fmt == "ZIPX":
        choose(w, "方法", "Store")
        inspect(w, result, fmt, "Store")
    target = source.with_name(source.name + SUFFIXES[fmt.lower()])
    w.shot("02-new-format")
    w.button("开始压缩", Access.BUTTON)
    receipt(w, [target], True, result)
    return target


def verify(source, output, result):
    before = stamps([output])
    if output.suffix == ".zipx":
        with zipfile.ZipFile(output) as z:
            require(z.namelist() == [NAME] and z.testzip() is None, "Incorrect ZIPX inventory")
            entry = z.getinfo(NAME)
            require(entry.compress_type == zipfile.ZIP_STORED and not (entry.flag_bits & 1),
                    "Expected an ordinary unencrypted Store entry")
            payload = z.read(NAME)
    else:
        with tarfile.open(output, "r:gz") as tar:
            require(tar.getnames() == [NAME] and tar.getmember(NAME).isfile(), "Wrong TGZ member")
            with tar.extractfile(NAME) as stream:
                payload = stream.read()
    require(payload == source.read_bytes() == PAYLOAD and stamps([output]) == before,
            "Output changed during inspection or failed independent readback")
    require(output.stat().st_mtime_ns != source.stat().st_mtime_ns, "Dormant archive time applied")
    result.update(archive_sha256=digest(output), decoded_bytes=len(payload))


@contextmanager
def sheet(exe, source, profile, out, result):
    with launch(exe, ["--compress-files", source], profile, out, result, accept_exit=True) as w:
        w.app.check(w.hwnd)
        require(w.app.exe == exe.resolve() and w.app.profile == profile.resolve()
                and w.record["desktop"].startswith("QzBench")
                and not w.record["webview_instrumented"]
                and (profile / ".qing-bench").read_bytes() == b"isolated-v1",
                "Expected the isolated native workbench")
        w.ax.request_enablement()
        begin(w, shell=True)
        w.wait_for("文件  " + NAME, Access.ENTRY)
        yield w


def run(exe, root, out, result, *, case):
    hosted = (os.environ.get("RUNNER_ENVIRONMENT") == "github-hosted"
              and os.environ.get("RUNNER_OS") == "Windows"
              and os.environ.get("RUNNER_ARCH") == "X64"
              and os.environ.get("QING_ZIP_ISOLATED") == "1"
              and os.environ.get("GITHUB_WORKSPACE")
              and os.path.samefile(os.environ["GITHUB_WORKSPACE"], ROOT)
              and root.parent == ROOT / "evidence" / "scratch")
    require((hosted or root.drive.upper() == "G:") and root.name.startswith("qing-native-")
            and root.resolve(strict=True) == root
            and root.is_relative_to((ROOT / "evidence").resolve(strict=True))
            and not any(root.iterdir()), "Use a new G: worktree evidence directory or hosted scratch fixture")
    source = root / NAME
    profile = root / "profile"
    initial_presets = [legacy_iso()] if case == "legacy_iso" else []
    seed(profile, reduceMotion=True, openAfter=False, closeAfter=False, profiles=initial_presets)
    if initial_presets:
        result["settings_before"] = stamps([settings(profile)])
    put(source, PAYLOAD)
    old = 1_609_603_200_000_000_000
    os.utime(source, ns=(old, old))
    initial = stamps([source])
    result.update(initial=initial)
    output = None
    try:
        with sheet(exe, source, profile, out, result) as w:
            if case in GROUPS:
                matrix(w, result, case)
            elif case == "method_rules":
                method_rules(w, result)
            elif case in ("word_format", "word_valid"):
                word_switch(w, result, profile, case == "word_valid")
            elif case == "preset_iso":
                preset_iso(w, result, profile)
            elif case == "legacy_iso":
                apply_legacy(w, result, profile)
            elif case == "empty_password":
                empty_password(w, result)
            elif case in ("write_tgz", "write_zipx"):
                output = write(w, result, source, case[6:].upper())
            else:
                raise AssertionError("Unrecognized format-control scenario")
            if output is None:
                w.key(wc.VK_ESCAPE)
        if case == "preset_iso":
            with sheet(exe, source, profile, out, result) as w:
                reload_iso(w, result)
                w.key(wc.VK_ESCAPE)
        if output is not None:
            verify(source, output, result)
            prefs = read_prefs(profile)
            require(not prefs.get("compressionTimes") and not prefs.get("profiles"),
                    "Inactive time options or an invalid preset persisted")
    finally:
        if initial_presets:
            result["settings_after"] = stamps([settings(profile)])
            require(result["settings_before"] == result["settings_after"]
                    and read_prefs(profile).get("profiles") == initial_presets,
                    "Legacy settings changed on disk")
            result.update(legacy_disk_unchanged=True)
        require(stamps([source]) == initial, "Source changed")
        result.update(source_unchanged=True)
        expected_files = {source, profile} if output is None else {source, profile, output}
        require(set(root.iterdir()) == expected_files, "Unexpected output, split file or temporary")
        result.update(artifacts_checked=True)


SCENARIOS = (*GROUPS, "method_rules", "word_format", "word_valid", "preset_iso",
             "empty_password", "write_tgz", "write_zipx", "legacy_iso")
CASES = {name: partial(run, case=name) for name in SCENARIOS}


if __name__ == "__main__":
    require(sorted(fmt for group in GROUPS.values() for fmt in group) == sorted(ALL_FORMATS),
            "Creation format matrix is incomplete")
    raise SystemExit(main(CASES))
