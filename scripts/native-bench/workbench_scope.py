"""Selection-specific prompts and deliberately supplied, ephemeral credentials."""
import secrets
import time
import zipfile

import win32con as wc

from creation_controls import choose
from workbench import Access, TEXT, archive, main, require, until
from workbench_add import source
from workbench_vault import checked, launch, protected, type_known

SELECTION = "已选 1 项"
ALL = "整个压缩包"
DEEP = "深度解压内层压缩包"
ROOT = "输入当前根包的密码"


def roomy(w):
    scale = w.input.scale
    w.input.resize(round(scale*1080), round(scale*1060))
    time.sleep(.18)


def change_range(w, old, new):
    w.button("解压范围 " + old)
    w.button(new, Access.MENU)
    w.wait_for("解压范围 " + new)


def plain(w):
    for name in ("密码", "显示密码", "从密码本选择", "成功解压后记住用过的密码"):
        w.absent(name)


# Publication precedes verification. Check both the bytes and the final
# status before WM_CLOSE, otherwise the app may correctly request consent
# to cancel a still-running extraction.
def mixed(exe, root, out, result):
    profile = root/"profile"
    known = secrets.token_hex(14)
    sample = root/"mixed.zip"
    sample.write_bytes(archive({"public.txt": TEXT}))
    addon = root/"private.txt"
    payload = b"a separately protected entry"
    addon.write_bytes(payload)
    with launch(exe, [sample], profile, out, result) as w:
        w.wait_for("public.txt", Access.ENTRY)
        w.button("添加", Access.BUTTON)
        source(w, addon)
        w.button("为新写入的文件设置密码")
        type_known(w, "密码", known)
        type_known(w, "确认密码", known)
        w.button("添加", Access.BUTTON)
        w.wait_for("private.txt", Access.ENTRY)
    checked(profile, known, False)
    with zipfile.ZipFile(sample) as z:
        require(z.getinfo("private.txt").flag_bits & 1, "Missing encrypted entry flag")
        require(not z.getinfo("public.txt").flag_bits & 1 and z.read("public.txt") == TEXT,
                "Unexpected change to public entry")
    before = sample.read_bytes()
    target = root/"mixed"
    public = target/"public.txt"
    private = target/"private.txt"
    with launch(exe, [sample], profile, out, result) as w:
        roomy(w)
        w.button("public.txt", Access.ENTRY)
        w.button("解压选中", Access.BUTTON)
        w.wait_for("解压范围 " + SELECTION)
        plain(w)
        w.shot("01-public")
        change_range(w, SELECTION, ALL)
        w.wait_for("密码", Access.EDIT)
        w.shot("02-whole")
        type_known(w, "密码", known)
        change_range(w, ALL, SELECTION)
        plain(w)
        w.button("解压", Access.BUTTON)
        until(lambda: public.read_bytes() == TEXT, "Public member was not restored")
        w.wait_for(f"智能解压  ·  {sample.name}  ·  已完成", Access.BUTTON)
        require(not private.exists(), "Selection expanded to another member")
        w.wait_for("public.txt", Access.ENTRY)
        w.shot("03-public-complete")
    checked(profile, known, False)
    with launch(exe, [sample], profile, out, result) as w:
        roomy(w)
        w.button("private.txt", Access.ENTRY)
        w.button("解压选中", Access.BUTTON)
        w.wait_for("解压范围 " + SELECTION)
        w.wait_for("密码", Access.EDIT)
        w.shot("04-protected")
        type_known(w, "密码", known)
        w.button("解压", Access.BUTTON)
        until(lambda: private.read_bytes() == payload, "Protected member was not restored")
        w.wait_for(f"智能解压  ·  {sample.name}  ·  已完成", Access.BUTTON)
    checked(profile, known, False)
    require(sample.read_bytes() == before and addon.read_bytes() == payload and public.read_bytes() == TEXT,
            "An original or previously restored file changed")
    result.update(mixed=True, typed_then_hidden=True, scopes_confirmed=True, verified_bytes=True)


def headers(exe, root, out, result):
    profile = root/"profile"
    known = secrets.token_hex(14)
    source_file = root/"letter.txt"
    source_file.write_bytes(TEXT)
    with launch(exe, ["--compress-files", source_file], profile, out, result) as w:
        w.wait_for("开始压缩", Access.BUTTON)
        roomy(w)
        choose(w, "格式", "7Z")
        w.button("设置密码")
        w.wait_for("加密文件名")
        type_known(w, "密码", known)
        type_known(w, "确认密码", known)
        w.button("开始压缩", Access.BUTTON)
        w.wait_for("查看结果")
    checked(profile, known, False)
    generated = list(root.glob("*.7z"))
    require(len(generated)==1, "Expected one 7Z")
    result["output_name"] = generated[0].name
    before = generated[0].read_bytes()
    target = root/"restore"
    target.mkdir()
    sample = target/"letter.7z"
    sample.write_bytes(before)
    output = target/"letter"/"letter.txt"
    with launch(exe, [sample], profile, out, result) as w:
        w.wait_for("需要密码")
        w.absent("letter.txt")
        w.shot("01-header-prompt")
        w.key(wc.VK_ESCAPE)
        require(not output.exists(), "Cancellation produced a file")
    checked(profile, known, False)
    with launch(exe, [sample], profile, out, result) as w:
        w.wait_for("需要密码")
        type_known(w, "密码", known)
        w.button("继续", Access.BUTTON)
        w.button("letter.txt", Access.ENTRY)
        w.button("解压选中", Access.BUTTON)
        w.wait_for("解压范围 " + SELECTION)
        w.wait_for("密码", Access.EDIT)
        w.button("解压", Access.BUTTON)
        until(lambda: output.read_bytes() == TEXT, "Header-protected scope did not restore")
        w.wait_for(f"智能解压  ·  {sample.name}  ·  已完成", Access.BUTTON)
    checked(profile, known, False)
    require(sample.read_bytes() == before and source_file.read_bytes() == TEXT, "Source changed")
    result.update(header_prompt=True, cancel_untouched=True, selected_scope_protected=True,
                  verified_bytes=True)


def optional_root(exe, root, out, result):
    profile = root/"profile"
    sample = root/"plain.zip"
    before = archive({"public.txt": TEXT})
    sample.write_bytes(before)
    with launch(exe, [sample], profile, out, result) as w:
        roomy(w)
        w.wait_for("public.txt", Access.ENTRY)
        w.button("解压到", Access.BUTTON)
        plain(w)
        w.absent(ROOT)
        w.button(DEEP)
        w.wait_for(ROOT)
        plain(w)
        w.shot("01-collapsed")
        w.button(ROOT)
        require(w.wait_for("密码", Access.EDIT).focus, "Optional field did not receive focus")
        w.wait_for("密码仅用于当前根包，遇到加密的内层包时需单独确认。")
        w.shot("02-explicit")
        w.button(DEEP)
        w.absent(ROOT)
        plain(w)
        w.key(wc.VK_ESCAPE)
    require(sample.read_bytes() == before and not (root/"plain").exists(), "Preview changed files")
    result.update(deep_only=True, explicit_input=True, cancelled=True)


if __name__ == "__main__":
    raise SystemExit(main({fn.__name__: protected(fn) for fn in (mixed, headers, optional_root)}))
