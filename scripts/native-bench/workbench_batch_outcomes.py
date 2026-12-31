"""Inspect batch receipts on private HWNDs. Skip or keep both, never overwrite."""
import win32con as wc

from creation_controls import seed
from workbench import Access, ROOT, archive, launch, main, require, same_tree, until
from workbench_batch import batch, unchanged
from workbench_focus_windows import expect_focus
from workbench_many_results import put, stamps

COUNT = 13
DETAILS = "查看明细"
RETRY = "重试跳过项"


def fixture(root):
    require(root.name.startswith("qing-native-") and root.resolve() == root
            and root.is_relative_to((ROOT/"evidence").resolve()) and not any(root.iterdir()),
            "Use only an empty directory in the private test workspace")
    seed(root/"profile", overwrite="skip", openAfter=False, closeAfter=False, reduceMotion=True)
    first, second = root/"alpha.zip", root/"reports.zip"
    saved = root/"2-reports"
    saved.mkdir()
    existing = {f"note-{i:02}.txt": f"original-{i}".encode() for i in range(COUNT)}
    existing["note-00 (1).txt"] = b"reserved"
    for name, content in existing.items():
        put(saved/name, content)
    members = {f"note-{i:02}.txt": f"from-zip-{i}".encode() for i in range(COUNT)}
    originals = {
        first: archive({"first.txt": b"first"}),
        second: archive({**members, "once.txt": b"published once"}),
    }
    for path, data in originals.items():
        put(path, data)
    return originals, saved, existing, members


def check_selected(b, n, expected, seen):
    def matches():
        controls = b.ax.snapshot()
        names = {i.name for i in controls if i.role != Access.ENTRY}
        entries = [i for i in controls if i.role == Access.ENTRY]
        active = [i.name for i in entries if i.focus]
        if len(active) != 1 or f"{n+1} / {COUNT}" not in names:
            return False
        label, _, detail = active[0].partition("\n")
        if label not in expected or detail != expected[label] or detail not in names:
            return False
        require(0 < len(entries) < COUNT, "Expected a virtual viewport")
        require(not {RETRY, "开始重试", "新批次", "查看输出"}.intersection(names),
                "Underlying commands exposed while reviewing details")
        seen.add(label)
        return True

    until(matches, f"Row {n+1} did not display its actual output and origin", timeout=5)


def inspect(b, sample, expected, phase, *, historical=False, keyboard=False):
    def source():
        return next((i.name for i in b.ax.snapshot()
                     if i.role == Access.ENTRY and str(sample) in i.name), None)

    until(source, "Missing archive from the batch receipt")
    name = source()
    b.button(name, Access.ENTRY)
    expect_focus(b, name)
    b.wait_for(DETAILS, Access.BUTTON)
    if keyboard:
        b.submit()
    else:
        b.button(DETAILS, Access.BUTTON)
    heading = "历史解压明细" if historical else "本轮解压明细"
    b.wait_for(f"{heading}    {COUNT} 项")
    seen = set()
    check_selected(b, 0, expected, seen)
    b.shot(f"{phase}-first")
    b.key(wc.VK_NEXT)
    check_selected(b, 6, expected, seen)
    b.key(wc.VK_END)
    check_selected(b, COUNT-1, expected, seen)
    b.shot(f"{phase}-last")
    b.key(wc.VK_HOME)
    seen.clear()
    for n in range(COUNT):
        if n:
            b.key(wc.VK_DOWN)
        check_selected(b, n, expected, seen)
    require(seen == set(expected), "Did not reach all distinct paths")
    if keyboard:
        b.key(wc.VK_ESCAPE)
    else:
        b.button("返回批次", Access.BUTTON)
    b.wait_for(DETAILS, Access.BUTTON)
    expect_focus(b, name)
    b.shot(f"{phase}-return")


def details(exe, root, out, result):
    originals, folder, existing, members = fixture(root)
    first, second = originals
    protected = [*originals, *(folder/name for name in existing)]
    before = stamps(protected)
    baseline = {**existing, "once.txt": b"published once"}
    with launch(exe, [], root/"profile", out, result) as w, batch(w) as b:
        b.add(first)
        b.add(second)
        b.button("批量解压")
        b.button("跳过")
        b.button("开始解压")
        b.wait_for(RETRY)
        same_tree(root/"1-alpha", {"first.txt": b"first"})
        same_tree(folder, baseline)
        protected.extend((root/"1-alpha/first.txt", folder/"once.txt"))
        stable = stamps(protected)
        skipped = {f"跳过条目    {member}": f"{folder/member}\n包内    {member}" for member in members}
        inspect(b, second, skipped, "01-skipped", keyboard=True)
        same_tree(folder, baseline)
        require(stamps(protected) == stable, "Review changed existing output")
        b.button(RETRY)
        b.wait_for("开始重试")
        b.absent(DETAILS)
        b.button("自动改名", Access.TAB)
        same_tree(folder, baseline)
        b.button("开始重试")
        b.wait_for("新批次")
        b.absent(RETRY)
        b.absent("替换")
        actual = {p.name: p.read_bytes() for p in folder.iterdir() if p.is_file()}
        added = {n: data for n, data in actual.items() if n not in baseline}
        require(sorted(added.values()) == sorted(members.values()),
                "Retry did not publish exactly the previously skipped bytes")
        renamed = {}
        by_data = {data: name for name, data in members.items()}
        for new, data in added.items():
            old = by_data[data]
            renamed[f"保留两份    {new}"] = f"{folder/new}\n原目标    {folder/old}"
        inspect(b, second, renamed, "02-renamed")
        b.button("新批次")
        b.button("上批结果")
        inspect(b, second, renamed, "03-history", historical=True, keyboard=True)
        b.absent(RETRY)
    same_tree(root/"1-alpha", {"first.txt": b"first"})
    same_tree(folder, {**baseline, **added})
    require(stamps(protected) == stable and all(stable[n] == v for n, v in before.items()),
            "A source or prior output changed")
    unchanged(result, originals)
    result.update(skipped=len(skipped), renamed=len(renamed), history=len(renamed),
                  restored_archive_cursor=True, preserved_prior_files=True,
                  renamed_paths=sorted(added))


if __name__ == "__main__":
    raise SystemExit(main({"details": details}))
