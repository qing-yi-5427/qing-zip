"""Exercise the actual x64 WebView on a private desktop using ordinary temporary files."""

import argparse
import hashlib
import json
import runpy
import time
import zipfile
from pathlib import Path

daily = runpy.run_path(str(Path(__file__).with_name("check-daily-desktop.py")))
launch, click, action, fill, wait_file, shot, complete = [
    daily[k]
    for k in ("launch", "click", "action", "fill", "wait_file", "shot", "complete")
]


def arc(path, items):
    with zipfile.ZipFile(path, "w", compression=zipfile.ZIP_DEFLATED) as z:
        for name, data in items.items():
            z.writestr(name, data)
    return path


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--exe", type=Path, required=True)
    parser.add_argument("--out", type=Path, required=True)
    parser.add_argument(
        "--cases",
        nargs="+",
        choices=("edit", "batch", "search", "encoding", "layout", "display", "partial"),
        default=["edit", "batch", "search", "encoding", "layout", "display", "partial"],
    )
    args = parser.parse_args()
    exe = args.exe.resolve(strict=True)
    out = args.out.resolve()
    out.mkdir(parents=True, exist_ok=True)
    result = {
        "launches": [],
        "exe_sha256": daily["desktop"]["digest"](exe),
        "dll_sha256": daily["desktop"]["digest"](exe.with_name("qing_zip_app.dll")),
    }

    def save(name, data):
        (out / name).write_text(
            json.dumps(data, indent=2, ensure_ascii=False) + "\n", encoding="utf-8"
        )

    def make(path, data, many=False):
        with zipfile.ZipFile(path, "w", compression=zipfile.ZIP_DEFLATED) as z:
            z.writestr("file.txt", data)
            if many:
                for i in range(1, 12):
                    z.writestr(f"图片/现场{i:03d}.jpg", b"demo")
                z.writestr("合同/入库申请.docx", b"demo")
                z.writestr("readme.md", b"demo")
        return path

    def resize(p, w, h, scale=1):
        p.call(
            "Emulation.setDeviceMetricsOverride",
            width=w,
            height=h,
            deviceScaleFactor=scale,
            mobile=False,
        )
        p.settle()
        time.sleep(0.22)

    def batch(p, files, folder, policy):
        action(p, "app-menu")
        click(p, '[data-menu="tools"]')
        action(p, "batch")
        if p.js("!!document.querySelector('[data-action=batch-new]')"):
            action(p, "batch-new")
        fill(p, "qa-batch-inputs", "\n".join(str(v) for v in files))
        fill(p, "qa-batch-op", "extract", "change")
        fill(p, "qa-batch-dest", folder)
        fill(p, "qa-batch-conflict", policy, "change")
        p.wait(
            "document.querySelectorAll('#qa-batch-plan li').length===" + str(len(files))
        )

    def record(p, name):
        p.settle()
        time.sleep(0.2)
        shot(p, out, name)
        info = p.js("""(()=>{
  const vis=e=>e.getClientRects().length&&e.checkVisibility({visibilityProperty:true})&&(!e.closest('details:not([open])')||e.matches('summary')||e.closest('summary')),label=e=>e.innerText?.trim()||e.getAttribute('aria-label')||e.title||e.id;
  const dialog=document.querySelector('.qa-dialog');
  const el=dialog||document.querySelector('#qa-main'),area=dialog?.querySelector('.oa-dialog-body')||el;
  const list=sel=>[...el.querySelectorAll(sel)].filter(vis),get=e=>{let b=e.getBoundingClientRect();return [e.id||e.className?.toString(),label(e)?.slice(0,70),...['x','y','width','height'].map(k=>Math.round(b[k])),getComputedStyle(e).fontSize,getComputedStyle(e).color]};
  const buttons=list('button,input,select,summary,[role=button]'),texts=list('p,small, .qa-sub, .oa-source-disposition').filter(e=>!e.querySelector('.qa-sub')&&e.innerText.trim());
  const scrolling=list('*').filter(n=>n.scrollHeight>n.clientHeight+2&&['auto','scroll'].includes(getComputedStyle(n).overflowY)).map(e=>[e.id||String(e.className),e.scrollHeight,e.clientHeight]);
  const vp=area.getBoundingClientRect();
  return {viewport:[innerWidth,innerHeight,devicePixelRatio],size:[area.scrollWidth,area.clientWidth,area.scrollHeight,area.clientHeight],text:el.innerText,focus:document.activeElement?.id||document.activeElement?.dataset?.action||'',captions:texts.map(get),buttons:buttons.map(get),clipped:buttons.filter(e=>area.contains(e)&&e.getBoundingClientRect().bottom>vp.bottom+1).map(label),scrolling,ellipses:list('*').filter(e=>e.scrollWidth>e.clientWidth+2&&getComputedStyle(e).textOverflow==='ellipsis').slice(0,16).map(get)};
  })()""")
        result[name] = info
        print(
            name,
            info["size"],
            "hints",
            len(info["captions"]),
            "below",
            info["clipped"][:4],
            flush=True,
        )
        save("windows.json", result)

    def check_edit(here):
        def inventory(path):
            with zipfile.ZipFile(path) as z:
                assert len(z.infolist()) == len(set(z.namelist()))
                return {
                    i.filename: hashlib.sha256(z.read(i)).hexdigest()
                    for i in z.infolist()
                }

        def digest(path):
            return hashlib.sha256(path.read_bytes()).hexdigest()

        def read_body(p):
            return p.js("document.body.innerText")

        for changed in (True, False):
            root = here / ("raced" if changed else "normal")
            root.mkdir()
            f = arc(root / "a.zip", {"docs/old.txt": b"original", "keep.txt": b"old"})
            with launch(exe, f, root / "web", result) as p:
                resize(p, 780, 620)
                click(p, '[data-select="docs/"]')
                click(p, '#oa-selection-actions [data-action="delete"]')
                p.wait("!!document.querySelector('#oa-delete-selection')")
                if changed:
                    arc(
                        root / "new.zip",
                        {
                            "docs/old.txt": b"new",
                            "docs/unseen.txt": b"never selected",
                            "keep.txt": b"new",
                        },
                    ).replace(f)
                before = digest(f)
                initial = inventory(f)
                action(p, "delete-submit")
                if changed:
                    p.wait(
                        "document.body.innerText.includes('刷新')||document.body.innerText.includes('已变化')"
                    )
                else:
                    p.wait(
                        "document.querySelector('#qa-overlay').hidden && !document.querySelector('[data-select=\"docs/\"]')"
                    )
                name = "changed" if changed else "control"
                record(p, "delete-" + name)
                print(name, read_body(p)[-240:])
                final = inventory(f)
                deletion = result.setdefault("deletion", {})
                deletion[name] = {
                    "before": before,
                    "after": digest(f),
                    "initial": initial,
                    "final": final,
                }
                assert final == (
                    initial if changed else {"keep.txt": initial["keep.txt"]}
                )
                if changed:
                    assert digest(f) == before
                    assert p.js(
                        "document.querySelector('#oa-selection-actions').hidden"
                    )
                    refresh = p.js(
                        "!!document.querySelector('.qa-jobcard [data-action=refresh-archive]')"
                    )
                    assert refresh
                    click(p, ".qa-jobcard [data-action=refresh-archive]")
                    p.wait(
                        "document.querySelector('#qa-overlay').hidden && !!document.querySelector('[data-select]')"
                    )
                    assert digest(f) == before
                    deletion[name]["refresh_button"] = refresh
        for prefixed in (True, False):
            root = here / ("prefixed" if prefixed else "typed")
            root.mkdir()
            f = arc(
                root / "a.zip",
                {
                    "./a.txt" if prefixed else "a.txt/nested.txt": b"old",
                    "keep.txt": b"keep",
                },
            )
            incoming = root / "a.txt"
            incoming.write_bytes(b"new")
            before = digest(f)
            initial = inventory(f)
            with launch(exe, f, root / "web", result) as p:
                resize(p, 780, 620)
                action(p, "add")
                p.wait("!!document.querySelector('#qa-edit-inputs')")
                fill(p, "qa-edit-inputs", incoming)
                action(p, "add-submit")
                p.wait(
                    "document.querySelector('#qa-overlay').hidden||!!document.querySelector('#qa-formerror')?.innerText"
                )
                name = "prefix" if prefixed else "type"
                record(p, "add-" + name)
                print(name, read_body(p)[-240:])
                final = inventory(f)
                result[name] = {
                    "original": before,
                    "after": digest(f),
                    "initial": initial,
                    "final": final,
                }
                if prefixed:
                    assert final == {
                        "a.txt": digest(incoming),
                        "keep.txt": initial["keep.txt"],
                    }, final
                else:
                    assert final == initial and digest(f) == before

    def check_batch(here):
        def waitBatch(p):
            p.wait(
                "!document.querySelector('#qa-overlay:not([hidden]) .qa-dialog [data-action=canceljob]') && !!document.querySelector('.oa-batch-outcome')"
            )
            p.settle()

        def bsummary(p):
            return p.js('document.querySelector(".oa-batch-outcome").innerText')

        def stamp(f):
            return [hashlib.sha256(f.read_bytes()).hexdigest(), f.stat().st_mtime_ns]

        for policy in ("skip", "overwrite", "late", "changed"):
            root = here / policy
            root.mkdir()
            output = root / "output"
            a = arc(
                root / "first.zip",
                {
                    "file.txt": b"one",
                    **(
                        {f"{i:03}.txt": b"small" for i in range(500)}
                        if policy == "late"
                        else {}
                    ),
                },
            )
            b = arc(root / "second.zip", {"file.txt": b"two"})
            first = output / "1-first/file.txt"
            last = output / "2-second/file.txt"
            for path in (first, last):
                path.parent.mkdir(parents=True)
                if policy != "late":
                    path.write_bytes(b"existing")
            before = [stamp(f) if f.is_file() else None for f in (first, last)]
            with launch(exe, a, root / "web", result) as p:
                resize(p, 780, 620)
                batch(p, [a, b], output, "skip" if policy == "skip" else "overwrite")
                action(p, "batch-start")
                if policy in ("overwrite", "changed"):
                    p.wait(
                        "!!document.querySelector('#oa-batch-approve')||!!document.querySelector('.oa-batch-outcome')"
                    )
                    record(p, "confirm-" + policy)
                    if policy == "changed":
                        last.write_bytes(b"newer-while-confirming")
                        before[1] = stamp(last)
                    click(p, "#oa-batch-approve")
                if policy == "late":
                    wait_file(first.parent / "000.txt")
                    assert not last.exists()
                    last.write_bytes(b"new-during-first")
                    before[1] = stamp(last)
                waitBatch(p)
                record(p, "end-" + policy)
                assert p.js("document.querySelector('#oa-task-panel').hidden"), (
                    "duplicate batch result"
                )
                summary = bsummary(p)
                print(policy, summary[:145], flush=True)
                after = [stamp(f) for f in (first, last)]
                result[policy] = {"before": before, "after": after, "summary": summary}
                if policy == "overwrite":
                    assert first.read_bytes() == b"one" and last.read_bytes() == b"two"
                if policy in ("late", "changed"):
                    assert (
                        first.read_bytes() == b"one"
                        and before[1] == after[1]
                        and "待确认" in summary
                    )
                if policy in ("late", "changed"):
                    assert "重新核对目标" in summary and "只重试失败项" not in summary
                    oldfirst = stamp(first)
                    action(p, "batch-retry-failed")
                    assert (
                        p.js("document.querySelector('#oa-batch-retry-policy').value")
                        == "overwrite"
                    )
                    action(p, "batch-retry-submit")
                    p.wait("!!document.querySelector('#oa-batch-approve')")
                    approval = p.js(
                        "document.querySelector('#oa-batch-approval').innerText"
                    )
                    assert (
                        last.name in approval
                        and "second.zip" in approval
                        and "first.zip" not in approval
                    )
                    assert stamp(last) == before[1]
                    click(p, "#oa-batch-approve")
                    waitBatch(p)
                    assert last.read_bytes() == b"two" and stamp(first) == oldfirst
                    result[policy]["after_review"] = bsummary(p)
                if policy == "skip":
                    assert (
                        before == after
                        and "未新增文件" in summary
                        and "跳过 2 项" in summary
                    )
                    action(p, "batch-retry-skipped")
                    action(p, "batch-retry-submit")
                    p.wait(
                        "!!document.querySelector('.oa-batch-outcome')&&document.querySelector('.oa-batch-outcome').innerText.includes('改名 2 项')"
                    )
                    record(p, "end-retry")
                    assert [stamp(first), stamp(last)] == before
                    for f, data in ((first, b"one"), (last, b"two")):
                        assert [
                            x.read_bytes() for x in f.parent.iterdir() if x != f
                        ] == [data]
                    result[policy]["after_retry"] = bsummary(p)

    def check_partial(here):
        # One bad stored member after the direct writer's bounded rollback
        # window. A second package skips a collision, so an incomplete total
        # must not be turned into "no new files" or automatic whole retries.
        bad = here / "broken.zip"
        with zipfile.ZipFile(bad, "w", compression=zipfile.ZIP_STORED) as z:
            for i in range(5120):
                z.writestr(f"{i:04}.txt", f"item {i}")
            z.writestr("zz-last.txt", b"terminal-check-value")
        body = bad.read_bytes()
        assert body.count(b"terminal-check-value") == 1
        bad.write_bytes(body.replace(b"terminal-check-value", b"serminal-check-value"))
        before = hashlib.sha256(bad.read_bytes()).hexdigest()
        safe = arc(here / "safe.zip", {"existing.txt": b"replacement"})
        output = here / "output"
        old = output / "2-safe/existing.txt"
        old.parent.mkdir(parents=True)
        old.write_bytes(b"kept")
        stamp = old.stat().st_mtime_ns
        with launch(exe, safe, here / "profile", result) as p:
            resize(p, 900, 690)
            batch(p, [bad, safe], output, "skip")
            action(p, "batch-start")
            p.wait("!!document.querySelector('.oa-batch-outcome')")
            p.js("document.querySelector('.oa-batch-outcome details').open=true")
            p.settle()
            panel = p.js("document.querySelector('.oa-batch-outcome').innerText")
            shot(p, out, "partial")
            files = sorted((output / "1-broken").glob("*.txt"))
            digest = hashlib.sha256()
            for member in files:
                data = member.read_bytes()
                assert data == f"item {int(member.stem)}".encode()
                digest.update(member.name.encode() + b"\x00" + data)
            result["partial"] = {
                "message": panel,
                "retained": len(files),
                "retained_digest": digest.hexdigest(),
                "archive_before": before,
                "archive_after": hashlib.sha256(bad.read_bytes()).hexdigest(),
                "old_unchanged": old.read_bytes() == b"kept"
                and old.stat().st_mtime_ns == stamp,
            }
            assert result["partial"]["old_unchanged"]
            assert result["partial"]["archive_after"] == before
            assert len(files) > 0 and f"已保留 {len(files)} 个" in panel, panel
            assert "部分完成" in panel and "写入数不完整" in panel
            assert "整包跳过 1" in panel and "成功 1" not in panel
            assert "中止的项目可能" not in panel
            assert "未新增" not in panel and "只重试失败项" not in panel
            assert not p.js(
                "!!document.querySelector('.oa-batch-outcome [data-action=batch-retry-failed]')"
            )

    def check_search(here):
        archive = here / "项目交接.zip"
        with zipfile.ZipFile(
            archive, "w", compression=zipfile.ZIP_STORED, allowZip64=True
        ) as z:
            for name, data in [("a-chosen.txt", b"a"), ("b-chosen.txt", b"b")]:
                z.writestr(name, data)
            for i in range(100000):
                z.writestr(f"pic-{i:06}.txt", b"pic")
        with launch(exe, archive, here / "profile", result) as p:
            resize(p, 780, 620)
            for k in ["a-chosen.txt", "b-chosen.txt"]:
                click(p, '[data-select="' + k + '"]')
            busy = p.js("""(()=>{
   const input=document.querySelector('#qa-search');
   input.value='a-chosen'; input.dispatchEvent(new Event('input',{bubbles:true}));
   const selected=document.querySelector('#oa-selection-actions [data-action="extract-selected"]');
   const busy=input.getAttribute('aria-busy'),disabled=selected.disabled;
   selected.click();
   return {busy,disabled,visible:!!document.querySelector('#qa-destination')};
   })()""")
            print("search", busy, flush=True)
            assert (
                busy["busy"] == "true" and busy["disabled"] and not busy["visible"]
            ), busy
            p.wait(
                "!document.querySelector('#qa-search').hasAttribute('aria-busy') && document.querySelectorAll('#qa-rows [data-select]').length===1"
            )
            record(p, "search-complete")
            action(p, "extract-selected")
            p.wait("!!document.querySelector('#qa-destination')")
            target = here / "output"
            target.mkdir()
            sentinel = target / "b-chosen.txt"
            sentinel.write_bytes(b"control")
            initial = sentinel.stat().st_mtime_ns
            fill(p, "qa-destination", target)
            if p.js("document.querySelector('#qa-smart').checked"):
                click(p, "#qa-smart")
            click(p, "#oa-output-tools button")
            p.wait(
                "document.querySelector('#oa-extract-file-list').innerText.includes('没有同名')"
            )
            record(p, "selected")
            action(p, "startextract")
            wait_file(target / "a-chosen.txt")
            complete(p)
            actual = {x.name: x.read_bytes().decode() for x in target.iterdir()}
            assert (
                actual == {"a-chosen.txt": "a", "b-chosen.txt": "control"}
                and sentinel.stat().st_mtime_ns == initial
            ), actual
            result.update(search=busy, output=actual)
            record(p, "scope-result")

    def check_encoding(here):
        for text, codec in [
            ("图片", "gbk"),
            ("目录", "gbk"),
            ("報告", "big5"),
            ("東京", "cp932"),
            ("사진", "cp949"),
        ]:
            name = text + ".txt"
            raw = name.encode(codec)
            f = here / (text + "-" + codec + ".zip")
            ascii_name = "A" * (len(raw) - 4) + ".txt"
            with zipfile.ZipFile(f, "w") as z:
                z.writestr(ascii_name, b"original")
                z.writestr("明确的UTF8.txt", b"flagged")
            data = f.read_bytes()
            assert data.count(ascii_name.encode()) == 2
            f.write_bytes(data.replace(ascii_name.encode(), raw))
            with launch(exe, f, here / ("profile" + text), result) as p:
                resize(p, 780, 620)
                names = lambda: p.js(
                    "[...document.querySelectorAll('#qa-rows [data-select]')].map(e=>e.dataset.select)"
                )
                initial = names()
                assert "明确的UTF8.txt" in initial and name in initial, initial
                if codec == "gbk":
                    assert p.js(
                        "!!document.querySelector('button[data-action=codepage]')"
                    )
                action(p, "app-menu")
                click(p, '[data-menu="view"]')
                action(p, "codepage")
                cp = {"gbk": "65001", "cp932": "932", "cp949": "949", "big5": "950"}[
                    codec
                ]
                fill(p, "oa-codepage", cp, "change")
                p.wait(
                    "document.querySelector('#oa-codepage-status').textContent.includes('预览文件名 ·')"
                )
                record(p, "preview-" + text)
                expected = raw.decode("utf8") if codec == "gbk" else name
                assert expected in p.js(
                    "document.querySelector('#oa-codepage-names').textContent"
                )
                action(p, "codepage-apply")
                p.wait("document.querySelector('#qa-overlay').hidden")
                p.settle()
                explicit = names()
                assert "明确的UTF8.txt" in explicit and expected in explicit, explicit
                if codec == "gbk":
                    action(p, "codepage")
                    fill(p, "oa-codepage", "", "change")
                    p.wait(
                        "document.querySelector('#oa-codepage-status').textContent.includes('预览文件名 ·')"
                    )
                    action(p, "codepage-apply")
                    p.wait("document.querySelector('#qa-overlay').hidden")
                    p.settle()
                    assert sorted(names()) == sorted(initial), (names(), initial)
                click(p, '[data-select="' + name + '"]')
                action(p, "extract-selected")
                dest = here / ("output" + text)
                fill(p, "qa-destination", dest)
                if p.js('document.querySelector("#qa-smart").checked'):
                    click(p, "#qa-smart")
                action(p, "startextract")
                wait_file(dest / name)
                complete(p)
                assert [x.name for x in dest.iterdir()] == [name] and (
                    dest / name
                ).read_bytes() == b"original"
                result[text] = {
                    "initial": initial,
                    "chosen": cp,
                    "explicit": explicit,
                    "extracted": name,
                }
                print(text, initial, explicit, flush=True)

    def check_layout(here):
        archive = here / "项目交接.zip"
        make(archive, b"demo", True)
        project = here / "摄影"
        project.mkdir()
        (project / "图.txt").write_text("只试普通文件", encoding="utf8")
        with launch(exe, archive, here / "profile", result) as p:
            resize(p, 780, 620)
            record(p, "01-files")
            action(p, "extract-menu")
            action(p, "extract-standard")
            record(p, "02-extract")
            click(p, "#oa-deep-extract")
            record(p, "03-deep")
            click(p, "#oa-deep-extract")
            fill(p, "oa-recycle-after", "recycle", "change")
            record(p, "04-recycle")
            click(p, "#oa-destination-details > summary")
            record(p, "05-extra")
            action(p, "close")
            action(p, "compress")
            p.wait("!!document.querySelector('#qa-inputs')")
            fill(p, "qa-inputs", project)
            record(p, "06-pack")
            action(p, "compression-advanced")
            record(p, "07-advanced")
            action(p, "close")
            click(p, '[data-view="tools"]')
            record(p, "08-tools")
            fill(p, "oa-tool-search", "分卷")
            action(p, "volume-create")
            record(p, "09-split")
            action(p, "close")
            click(p, '[data-view="settings"]')
            record(p, "10-settings")
            click(p, '[data-view="history"]')
            record(p, "11-history")
            click(p, '[data-view="files"]')
            action(p, "app-menu")
            click(p, '[data-menu="file"]')
            action(p, "close-archive")
            p.wait("!!document.querySelector('#oa-home-create-drop')")
            record(p, "12-home")
            assert p.js("""(()=>{
             const selected=document.querySelector('.oa-nav button[aria-current=true]');
             const marker=selected.parentElement.querySelector('.qa-motion-thumb');
             return !marker || marker.offsetWidth===selected.offsetWidth;
            })()"""), "navigation highlight wider than current sidebar"
            for shot_id in ["02-extract", "06-pack", "08-tools"]:
                assert not result[shot_id]["clipped"]
                width, client, height, visible = result[shot_id]["size"]
                assert width == client and height == visible
            assert len(result["08-tools"]["buttons"]) >= 14
            click(p, '[data-action="compress"]')
            p.wait("!!document.querySelector('#qa-inputs')")
            action(p, "close")

    def check_display(here):
        archive = here / "项目交接.zip"
        make(archive, b"demo", True)
        with launch(exe, archive, here / "profile", result) as p:
            for ratio, theme in [(1, "light"), (1.5, "dark"), (2, "light")]:
                resize(p, 780, 620, ratio)
                click(p, ".qa-theme-switch [data-theme=" + theme + "]")
                p.js(
                    "document.querySelector('#oa-toolbar [data-action=extract-menu]').focus()"
                )

                def press_enter():
                    for kind in ("keyDown", "keyUp"):
                        p.call(
                            "Input.dispatchKeyEvent",
                            type=kind,
                            key="Enter",
                            code="Enter",
                            windowsVirtualKeyCode=13,
                            text="\r" if kind == "keyDown" else "",
                        )

                press_enter()
                p.wait("document.activeElement?.dataset.action==='extract-standard'")
                press_enter()
                p.wait("!!document.querySelector('#qa-destination')")
                record(p, "extract-" + str(ratio))
                assert not result["extract-" + str(ratio)]["clipped"]
                p.call(
                    "Input.dispatchKeyEvent",
                    type="rawKeyDown",
                    key="Escape",
                    code="Escape",
                    windowsVirtualKeyCode=27,
                )
                p.call(
                    "Input.dispatchKeyEvent",
                    type="keyUp",
                    key="Escape",
                    code="Escape",
                    windowsVirtualKeyCode=27,
                )
                p.wait("document.querySelector('#qa-overlay').hidden")
                p.settle()
                assert p.js(
                    "document.activeElement?.dataset.action==='extract-menu'"
                ), "Focus not returned to the menu button"
                click(p, '[data-view="tools"]')
                record(p, "tools-" + str(ratio))
                assert (
                    p.js(
                        "document.querySelectorAll('.oa-toolcard:not([hidden])').length"
                    )
                    >= 14
                )
                assert not result["tools-" + str(ratio)]["clipped"]
                click(p, '[data-view="files"]')
            resize(p, 780, 620)
            p.call(
                "Emulation.setEmulatedMedia",
                features=[
                    {"name": "prefers-reduced-motion", "value": "reduce"},
                    {"name": "forced-colors", "value": "active"},
                ],
            )
            p.wait(
                "matchMedia('(forced-colors: active)').matches && matchMedia('(prefers-reduced-motion: reduce)').matches"
            )
            assert not p.js("QingMotion.enabled()")
            record(p, "contrast")
            click(p, "#oa-toolbar [data-action=compress]")
            assert p.js('!!document.querySelector("#qa-inputs")')
            record(p, "contrast-pack")
            action(p, "close")
            p.call("Emulation.setEmulatedMedia", features=[])
            resize(p, 1200, 800)
            click(p, '[data-select="file.txt"]')
            click(p, '[data-select="readme.md"]')
            record(p, "many")
            action(p, "extract-selected")
            record(p, "selected")
            assert "选中项目（2）" in result["selected"]["text"]
            action(p, "close")
            click(p, '[data-view="settings"]')
            record(p, "prefs")

    checks = {
        "display": check_display,
        "partial": check_partial,
        "edit": check_edit,
        "batch": check_batch,
        "search": check_search,
        "encoding": check_encoding,
        "layout": check_layout,
    }
    with daily["temporary_samples"]() as folder:
        for case in args.cases:
            here = Path(folder) / case
            here.mkdir()
            try:
                checks[case](here)
                result.setdefault("passed", []).append(case)
                print(case, "OK", flush=True)
            finally:
                save("windows.json", result)


if __name__ == "__main__":
    main()
