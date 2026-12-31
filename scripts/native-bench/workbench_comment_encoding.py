"""Isolated M03 probes for an existing Chinese ZIP comment.

Only the last character is removed in GPUI. Inspect the raw EOCD comment,
the unchanged prefix, and the member payload independently. Compare against
0.18 explicit-codepage or ACP behavior, and separately record byte fidelity.
"""
import ctypes
import hashlib
import zipfile

import win32con as wc
from workbench import Access, launch, main, require, same_archive, until
from workbench_changes import comment_body, stamp
from workbench_encoding_extract import choose

CONTENTS = {"ordinary.txt": b"known ordinary payload"}
TEXT = "资料归档中"


def edit(w):
    w.wait_for("ordinary.txt", Access.ENTRY)
    w.button("压缩包更多操作", Access.BUTTON)
    w.button("压缩包注释…", Access.MENU)
    w.wait_for("ZIP 注释")
    require(w.wait_for("注释", Access.EDIT).focus, "Missing comment editor focus")
    w.wait_for("保存", Access.BUTTON)


def legacy_write(text, codepage):
    # ZIP comments have no encoding flag. 0.18 favored exact legacy writes,
    # unless another reader in the same app would treat them as UTF-8.
    if codepage != 65001:
        try:
            page = f"cp{codepage}"
            candidate = text.encode(page, "strict")
            if candidate.decode(page, "strict") == text:
                try:
                    candidate.decode("utf8", "strict")
                except UnicodeDecodeError:
                    return candidate
        except (UnicodeError, LookupError):
            pass
    return text.encode("utf8")


def check(codec, explicit_gbk):
    def run(exe, root, out, result):
        require(root.name.startswith("qing-native-") and root == root.resolve(),
                "Expected disposable fixture")
        sample = root / "memo.zip"
        with zipfile.ZipFile(sample, "x", zipfile.ZIP_STORED) as archive:
            for name, data in CONTENTS.items():
                archive.writestr(name, data)
            archive.comment = TEXT.encode(codec)
        before = stamp(sample)
        body, old = comment_body(sample)
        expected = TEXT[:-1].encode(codec)
        codepage = 936 if explicit_gbk else ctypes.WinDLL("kernel32").GetACP()
        compatible = legacy_write(TEXT[:-1], codepage)
        require(old == TEXT.encode(codec) and expected != TEXT[:-1].encode(
            "gbk" if codec == "utf8" else "utf8"), "Ambiguous fixture")
        result.update(source_sha256=before[0], source_codec=codec,
                      filename_codepage="936" if explicit_gbk else "auto",
                      initial_comment_hex=old.hex(), same_encoding_hex=expected.hex(),
                      legacy_codepage=codepage, legacy_expected_hex=compatible.hex(),
                      initial_body_sha256=hashlib.sha256(body).hexdigest())
        with launch(exe, [sample], root / "profile", out, result) as w:
            if explicit_gbk:
                choose(w, "简体中文 GBK", list(CONTENTS))
            edit(w)
            w.shot("02-existing")
            w.key(wc.VK_ESCAPE)
            w.absent("ZIP 注释")
            require(stamp(sample) == before, "Opening the comment changed the source")
            edit(w)
            # No clipboard, WM_CHAR input or external font/locale setting.
            w.key(wc.VK_END)
            w.key(wc.VK_BACK)
            w.shot("03-edited")
            require(stamp(sample) == before, "ZIP changed before Save")
            w.button("保存", Access.BUTTON)
            until(lambda: stamp(sample)[0] != before[0], "No saved version")
            w.wait_for("ordinary.txt", Access.ENTRY)
            w.shot("04-saved")
            new_body, raw = comment_body(sample)
            same_archive(sample, CONTENTS)
            result.update(actual_comment_hex=raw.hex(), saved_sha256=stamp(sample)[0],
                          saved_body_sha256=hashlib.sha256(new_body).hexdigest(),
                          preserved_encoding=(raw == expected), body_unchanged=(new_body == body),
                          matches_legacy_policy=(raw == compatible),
                          matches_utf8=(raw == TEXT[:-1].encode("utf8")),
                          matches_gbk=(raw == TEXT[:-1].encode("gbk")))
            require(new_body == body, "Member bytes or archive metadata changed")
            require(raw in (compatible, expected), "Edited text did not round-trip")
        with launch(exe, [sample], root / "restart", out, result) as w:
            edit(w)
            w.shot("05-reopened")
            w.key(wc.VK_ESCAPE)
            w.absent("ZIP 注释")
        require(comment_body(sample) == (new_body, raw) and
                stamp(sample)[0] == result["saved_sha256"], "Reopening changed the archive")
        result["reopen_preserved"] = True
        require(result["preserved_encoding"], "Existing ZIP comment switched encodings")

    return run


def limit(exe, root, out, result):
    # The new character would fit a GBK re-encoding, but not this comment's
    # existing UTF-8 encoding. Break long text into ordinary editing lines.
    sample = root / "limit.zip"
    text = ("界" * 21 + "\n") * 1023 + "界" * 21
    require(len(text.encode("utf8")) == 65535, "Expected an exact EOCD boundary")
    with zipfile.ZipFile(sample, "x", zipfile.ZIP_STORED) as archive:
        for name, data in CONTENTS.items():
            archive.writestr(name, data)
        archive.comment = text.encode("utf8")
    body, original = comment_body(sample)
    before = stamp(sample)
    with launch(exe, [sample], root / "profile", out, result) as w:
        choose(w, "简体中文 GBK", list(CONTENTS))
        edit(w)
        w.key(wc.VK_RIGHT)
        w.key(wc.VK_END)
        w.input.text("!")
        w.button("保存", Access.BUTTON)
        w.wait_for("注释占 65536 字节，最多可保存 65535 字节。请缩短后重试。")
        require(w.wait_for("注释", Access.EDIT).focus and stamp(sample) == before,
                "Overlong comment stole focus or touched the original")
        w.shot("01-limit")
        # Backspace the exclamation point and one three-byte character. If
        # the rejected draft was reset the resulting text cannot match.
        w.key(wc.VK_BACK)
        w.key(wc.VK_BACK)
        w.input.text("end")
        w.button("保存", Access.BUTTON)
        expected = original[:-3] + b"end"
        until(lambda: comment_body(sample) == (body, expected),
              "Corrected draft was lost, re-encoded, or changed ZIP content", 25)
        w.wait_for("ordinary.txt", Access.ENTRY)
        w.shot("02-corrected")
    require(comment_body(sample) == (body, expected), "Closing changed the archive")
    same_archive(sample, CONTENTS)
    result.update(rejected_bytes=65536, saved_bytes=len(expected), preserved_encoding=True,
                  preserved_draft=True, body_unchanged=True, saved_sha256=stamp(sample)[0])


if __name__ == "__main__":
    raise SystemExit(main({
        "utf8_auto": check("utf8", False),
        "utf8_with_gbk": check("utf8", True),
        "gbk_with_gbk": check("gbk", True),
        "limit": limit,
    }))
