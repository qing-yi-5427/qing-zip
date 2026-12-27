"""Exercise qing-zip in a private desktop with an isolated DPAPI vault and ordinary files."""
import argparse
import json
import os
from pathlib import Path
import runpy
import subprocess
import tempfile
import time

from playwright.sync_api import Error, expect

desktop = runpy.run_path(str(Path(__file__).with_name("check-nested-multi-layer.py")))
private_process = desktop["private_process"]
digest = desktop["digest"]
temporary = runpy.run_path(str(Path(__file__).with_name("check-password-retry-gui.py")))["private_fixture"]


def close(page):
    try:
        page.evaluate("window.__TAURI__.core.invoke('window_action',{action:'close'})")
    except Error:
        pass


def wait_for_output(page, path):
    deadline = time.monotonic() + 35
    while not path.is_file() and time.monotonic() < deadline:
        page.wait_for_timeout(100)
    assert path.is_file(), (path.name, page.locator("body").inner_text()[-700:])
    expect(page.locator("#oa-task-compact-phase")).to_contain_text("已完成", timeout=15000)


def run(exe, root, out):
    cli = exe.with_name("obz.exe")
    local = root / "local"
    transient = root / "transient"
    for path in (local, transient, root / "roaming"):
        path.mkdir()
    env = dict(os.environ, LOCALAPPDATA=str(local), APPDATA=str(root / "roaming"),
               TEMP=str(transient), TMP=str(transient))

    def command(*args, password):
        subprocess.run([str(cli), *map(str, args), "--password-stdin"], check=True, env=env,
                       input=(password + "\n").encode(), capture_output=True, timeout=60,
                       creationflags=subprocess.CREATE_NO_WINDOW)

    content = root / "终点.txt"
    content.write_bytes(b"ordinary encrypted test output\n")
    inner = root / "inside.zip"
    outer = root / "多层 测试.7z"
    missing = root / "未保存密码.7z"
    visible = root / "可读目录.zip"
    first, second, wrong = "fixture outer", " inner fixture ", "newest unmatched"
    unknown = "not in fixture vault"
    command("create", inner, content, "--format", "zip", "--encryption", "AES256", password=second)
    command("create", outer, inner, "--format", "7z", "--header-encryption", password=first)
    command("create", missing, inner, "--format", "7z", "--header-encryption", password=unknown)
    command("create", visible, content, "--format", "zip", "--encryption", "AES256", password=unknown)
    source_hashes = {p: digest(p) for p in (outer, inner, content, missing, visible)}
    for index, password in enumerate((second, first, wrong)):
        command("vault-put", f"fixture{index}", "--label", f"record {index}", password=password)
    book = local / "OpenBandiZip/passwords.dpapi"
    assert book.is_file()
    book_hash = digest(book)
    old = outer.with_suffix("")
    old.mkdir()
    sentinel = old / "untouched.txt"
    sentinel.write_bytes(b"preserve")
    output = root / (old.name + " (2)")
    # Use the keep variant on a working host. Real shell recycling belongs to
    # the hosted test. Never change Explorer registration or user preferences here.
    with private_process(exe, root, ["--quick-extract-keep", outer]) as (page, *_):
        wait_for_output(page, output / content.name)
        assert list(output.iterdir()) == [output / content.name]
        assert digest(output / content.name) == source_hashes[content]
        assert sentinel.read_bytes() == b"preserve"
        expect(page.locator("#qa-open-password")).not_to_be_visible()
        expect(page.locator("#oa-deep-password")).not_to_be_visible()
        assert all(secret not in page.locator("body").inner_text() for secret in (first, second, wrong))
        assert all(secret not in page.evaluate("JSON.stringify(localStorage)") for secret in (first, second, wrong))
        page.screenshot(path=out / "quick.png")
        close(page)
    with private_process(exe, root, ["--quick-extract-keep", missing]) as (page, *_):
        field = page.locator("#oa-deep-password")
        expect(field).to_be_visible(timeout=35000)
        expect(field).to_have_value("")
        expect(page.locator("#oa-deep-node-reason")).to_contain_text("密码本中没有匹配的密码")
        assert not missing.with_suffix("").exists()
        assert digest(missing) == source_hashes[missing]
        page.screenshot(path=out / "no-match.png")
        field.fill(unknown)
        page.locator("[data-deep-action=resume]").click()
        recovered = missing.with_suffix("") / content.name
        wait_for_output(page, recovered)
        assert digest(recovered) == source_hashes[content]
        assert list(recovered.parent.iterdir()) == [recovered]
        close(page)
    with private_process(exe, root, outer) as (page, *_):
        expect(page.locator("[data-action=extract-menu]")).to_be_visible(timeout=35000)
        expect(page.locator("#qa-open-password")).not_to_be_visible()
        expect(page.locator("[data-select]").first).to_be_visible()
        assert inner.name in page.locator("body").inner_text()
        page.locator("[data-action=extract-menu]").click()
        page.locator("#oa-menu [data-action=extract-standard]").click()
        expect(page.locator("#oa-recycle-after")).to_have_value("keep")
        expect(page.locator("#qa-extract-password")).to_have_value(first)
        page.locator("#oa-deep-extract").check()
        keep = page.evaluate("window.__TAURI__.core.invoke('quick_extraction_settings')")["keep_initial"]
        expect(page.locator("#oa-recycle-after")).to_have_value("keep" if keep else "recycle")
        page.locator("#oa-recycle-after").select_option("keep")
        page.locator("#oa-deep-extract").uncheck()
        expect(page.locator("#oa-recycle-after")).to_have_value("keep")
        page.locator("#oa-deep-extract").check()
        expect(page.locator("#oa-recycle-after")).to_have_value("keep")
        page.locator("#qa-overlay [data-action=close]").last.click()
        close(page)
    with private_process(exe, root, visible) as (page, *_):
        button = page.locator("[data-action=quick-extract]")
        expect(button).to_be_visible(timeout=35000)
        button.click()
        field = page.locator("#oa-retry-password")
        expect(field).to_be_visible(timeout=25000)
        expect(field).to_have_value("")
        assert not (visible.with_suffix("") / content.name).exists()
        field.fill(unknown)
        page.locator("[data-action=extract-retry-submit]").click()
        retried = visible.with_suffix("") / content.name
        wait_for_output(page, retried)
        assert digest(retried) == source_hashes[content]
        close(page)
    with private_process(exe, root, inner) as (page, *_):
        button = page.locator("[data-action=quick-extract]")
        expect(button).to_be_visible(timeout=35000)
        page.locator("[data-entry]").first.dblclick()
        expect(page.locator("#oa-text-preview")).to_contain_text("ordinary encrypted test output", timeout=20000)
        page.locator("#qa-overlay [data-action=close]").last.click()
        button.click()
        single = inner.with_suffix("") / content.name
        wait_for_output(page, single)
        assert digest(single) == source_hashes[content]
        page.locator("[data-view=settings]").click()
        expect(page.locator("#oa-quick-menu")).to_be_enabled()
        expect(page.locator("[data-book-match]")).to_be_checked()
        expect(page.locator("[data-book-automatic]")).not_to_be_checked()
        expect(page.locator("#oa-keep-initial")).to_be_checked(checked=keep)
        page.locator("[data-action=jump-extract]").click()
        expect(page.locator("#oa-extract-settings-title")).to_be_in_viewport()
        page.screenshot(path=out / "settings.png")
        page.locator("[data-book-match]").uncheck()
        close(page)
    # Disabling matching survives a restart. A password prompt must precede
    # publication. Supply both passwords manually to finish the same session.
    with private_process(exe, root, ["--quick-extract-keep", outer]) as (page, *_):
        field = page.locator("#oa-deep-password")
        expect(field).to_be_visible(timeout=35000)
        assert not (root / (old.name + " (3)")).exists()
        assert digest(outer) == source_hashes[outer]
        field.fill(first)
        page.locator("[data-deep-action=resume]").click()
        expect(page.locator("[data-deep-action=manage]").first).to_be_visible(timeout=25000)
        page.locator("[data-deep-action=manage]").first.click()
        expect(field).to_have_value("")
        field.fill(second)
        page.locator("[data-deep-action=resume]").click()
        manual = root / (old.name + " (3)") / content.name
        wait_for_output(page, manual)
        assert digest(manual) == source_hashes[content]
        close(page)
    assert digest(book) == book_hash
    assert all(digest(path) == value for path, value in source_hashes.items())
    shared = exe.with_name("qing_zip_app.dll")
    return {"gui_sha256": digest(exe), "app_dll_sha256": digest(shared) if shared.is_file() else None,
            "private_desktop": True, "protected_directory": True, "keep_initial_preference": keep,
            "deep_default_matches_preference": True, "standard_keeps_original": True,
            "automatic_zip_extraction": True, "two_distinct_passwords": True, "newest_entry_wrong": True,
            "automatic_text_preview": True, "opt_out_and_manual_resume": True,
            "no_match_then_resume_with_saved_inner": True, "ordinary_miss_then_prompt": True,
            "dedicated_output_collision": True, "intermediate_archives_in_output": 0,
            "originals_and_vault_unchanged": True, "payload_sha256": digest(content),
            "not_exercised": ["Explorer click", "system recycle bin"]}


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--exe", type=Path, required=True)
    parser.add_argument("--out", type=Path, required=True)
    args = parser.parse_args()
    args.out.mkdir(parents=True, exist_ok=False)
    with temporary(Path(tempfile.gettempdir())) as fixture:
        result = run(args.exe.resolve(strict=True), fixture, args.out.resolve())
    result["fixture_removed"] = not fixture.exists()
    (args.out / "receipt.json").write_text(json.dumps(result, indent=2) + "\n", encoding="utf-8")
    print(json.dumps(result))
