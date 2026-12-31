"""Legacy-only interaction and render-callback diagnostics on a private desktop.

Uses Win32 messages for input, CDP solely for observation and a scripted
scroll workload. These times have different endpoints from PrintWindow,
GPUI paint callbacks or PresentMon. They must not be compared as if equal.
"""
from __future__ import annotations

import argparse
from datetime import datetime, timezone
import json
from pathlib import Path
import time

import win32con as wc

from benchmark import MARKER, SIZES, binding, fixture
from host import digest, ms, private_app, require, temporary_data
from inputs import WindowInput
from metrics import competing_compilers, distribution, platform_info


def scroll_callbacks(page, hz):
    # Apply the same displacement per callback independent of display mode.
    # This synthetic workload does not change application code.
    result = page.call("Runtime.evaluate", expression="""new Promise(resolve => {
        const view = document.querySelector('#oa-archive-scroll');
        const stamps = [], start = view.scrollTop, step = 6;
        function tick(t) {
            stamps.push(t);
            if (stamps.length === 201) {
                resolve({stamps, start, end: view.scrollTop,
                         visible: document.visibilityState === 'visible'});
            } else {
                view.scrollTop += step;
                requestAnimationFrame(tick);
            }
        }
        requestAnimationFrame(tick);
    })""", awaitPromise=True, returnByValue=True)
    require("exceptionDetails" not in result, "Could not observe archive viewport")
    data = result["result"]["value"]
    stamps = data.pop("stamps")
    intervals = [round(b-a, 3) for a, b in zip(stamps, stamps[1:])]
    require(data["visible"] and data["end"] > data["start"] + 1000
            and len(intervals) == 200 and min(intervals) > 0, "Missing or invalid scroll sample")
    data.update(intervals_ms=intervals, statistics=distribution(intervals),
                over_two_display_periods=sum(v > 2000/hz for v in intervals),
                over_50ms=sum(v > 50 for v in intervals))
    return data


def exercise(app, page, case, row, out):
    count = SIZES[case]
    hwnd = app.hwnd()
    initial = page.listing(MARKER, count)
    info = app.info(hwnd)
    require(initial["document_visible"] and initial["device_pixel_ratio"] == info["dpi"] / 96,
            "Unexpected document visibility or DPI")
    row.update(window=info, initial=initial, observed_ms={}, captures={},
               webview_version=page.js("navigator.userAgent"))
    control = WindowInput(app, hwnd, webview=True)

    def click(selector):
        page.settle()
        pos = page.position(selector)
        require(pos is not None, "Missing control " + selector)
        return control.click(*pos)

    def observe(name, start, expected, capture=False):
        if callable(expected):
            expected()
        else:
            page.wait(expected)
        row["observed_ms"][name] = ms(start)
        page.settle()
        if capture and row["rep"] == 1:
            time.sleep(.15)  # Keep screenshot work out of the latency measurement.
            path = out / f"{case}-{name}.png"
            app.capture(hwnd).save(path)
            row["captures"][path.name] = digest(path)

    def view(name):
        return f"!!document.querySelector('button[data-view={name}][aria-current=true]')"

    page.settle()
    observe("sort_desc", click("button[data-sort=name]"),
            lambda: page.listing(f"B{count-1:06d}-项目记录.txt", count), True)
    observe("extract_menu", click("button[data-action=extract-menu]"),
            "!!document.querySelector('#oa-menu [data-action=extract-standard]')", True)
    observe("first_dialog", click("#oa-menu [data-action=extract-standard]"),
            "document.activeElement.id === 'qa-destination'", True)
    observe("dismiss", control.key(wc.VK_ESCAPE), "document.querySelector('#qa-overlay').hidden")
    observe("settings_f5", control.key(wc.VK_F5), view("settings"), True)
    observe("tools", click("button[data-view=tools]"), view("tools"), True)
    observe("files", click("button[data-view=files]"),
            lambda: page.listing(f"B{count-1:06d}-项目记录.txt", count))
    _, _, width, height = info["client"]
    for name, w, h in [("narrow", width-180, height-120), ("restore", width, height)]:
        expected = f"innerWidth === {round(w / control.scale)} && innerHeight === {round(h / control.scale)}"
        observe(name, control.resize(w, h), expected, name == "narrow")
    observe("search_focus", click("#qa-search"), "document.activeElement.id === 'qa-search'")
    observe("search", control.text("B000024"),
            lambda: page.listing("B000024-项目记录.txt", 1), True)
    observe("clear", control.key(wc.VK_ESCAPE),
            lambda: page.listing(f"B{count-1:06d}-项目记录.txt", count))
    observe("dark", click("button[data-theme=dark]"),
            "!!document.querySelector('button[data-theme=dark][aria-pressed=true]')", True)
    observe("light", click("button[data-theme=light]"),
            "!!document.querySelector('button[data-theme=light][aria-pressed=true]')", True)
    row["scroll"] = scroll_callbacks(page, info["hz"])


def summary(rows):
    cases = {}
    for case in sorted({r["case"] for r in rows}):
        ok = [r for r in rows if r["case"] == case and r.get("exit") == 0]
        if not ok:
            continue
        times = {k: distribution([r["observed_ms"][k] for r in ok])
                 for k in ok[0]["observed_ms"]}
        cases[case] = dict(observed_ms=times, scroll=distribution(
            [v for r in ok for v in r["scroll"]["intervals_ms"]]),
            over_two_display_periods=sum(r["scroll"]["over_two_display_periods"] for r in ok),
            over_50ms=sum(r["scroll"]["over_50ms"] for r in ok))
    return cases


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--baseline", type=Path, required=True)
    parser.add_argument("--rounds", type=int, default=5)
    parser.add_argument("--out", type=Path, required=True)
    args = parser.parse_args()
    if args.rounds < 1:
        parser.error("Require positive round count")
    out = args.out.resolve()
    out.mkdir(parents=True, exist_ok=False)
    data = dict(started=datetime.now(timezone.utc).isoformat(), platform=platform_info(),
                build=binding(args.baseline), complete=False, rounds=args.rounds, trials=[],
                scope="Private WebView2 WM_* input to first DOM observation. Polling 12 ms. "
                      "rAF intervals during scripted scroll. No physical presentation measurement.",
                scripts={p.name: digest(p) for p in Path(__file__).parent.glob("*.py")})

    def save():
        data["statistics"] = summary(data["trials"])
        (out / "ui.json").write_text(json.dumps(data, indent=2, ensure_ascii=False), encoding="utf-8")

    try:
        with temporary_data() as root:
            for case in ("archive", "large"):
                source = fixture(root, case)
                sha = digest(source)
                for rep in range(1, args.rounds + 1):
                    row = dict(case=case, archive_sha256=sha, rep=rep,
                               compilers_at_start=competing_compilers())
                    data["trials"].append(row)
                    with private_app(args.baseline, [source], root / f"{case}-{rep}", row,
                                     webview=True) as app:
                        with app.legacy_page() as page:
                            exercise(app, page, case, row, out)
                    require(digest(source) == sha, "Archive was modified")
                    print(case, rep, row["observed_ms"], flush=True)
                    save()
        require(binding(args.baseline) == data["build"], "Package changed during testing")
        data["complete"] = True
    except Exception as error:
        data["error"] = repr(error)
        raise
    finally:
        save()


if __name__ == "__main__":
    main()
