"""Compare visible file-type groups against the actual selected archive entries."""
from functools import partial

from browser import hashes, only, zip_file
from workbench import Access, launch, main, require, until
from workbench_large_list import choose
from workbench_list_focus import inspect_selection


def exercise(exe, root, out, result, *, family, others):
    names = (*family, *others)
    sample = zip_file(root, "types.zip", {n: n.encode() for n in names})
    before = hashes([sample])
    with launch(exe, [sample], root / "profile", out, result) as w:
        only(w, *names)
        w.button(family[0], Access.ENTRY)
        first = {n: n == family[0] for n in names}
        until(lambda: inspect_selection(w, names) == first, "Single-row selection failed")
        w.shot("01-first")
        choose(w, "选择同类型")
        expected = {n: n in family for n in names}
        try:
            until(lambda: inspect_selection(w, names) == expected, "Unexpected same-type selection", 4)
        finally:
            result.update(selected=inspect_selection(w, names), expected=expected)
            w.shot("02-selection")
        choose(w, "取消选择同类型")
        until(lambda: not any(inspect_selection(w, names).values()), "Unexpected remaining selection")
        w.shot("03-cleared")
    require(hashes([sample]) == before, "Selection changed the archive")
    result["unchanged"] = True


CASES = {
    "volumes": partial(exercise, family=("a.7z.001", "a.7Z.002"),
                       others=("b.zip.001", "notes.001", "a.7z", "a.7z.001.txt")),
    "tar": partial(exercise, family=("report.tar.gz", "backup.TAR.GZ"),
                   others=("log.gz", "image.tar.xz", "receipt.tar.gz.pdf")),
    "plain": partial(exercise, family=("report.txt", "read.TXT"),
                     others=("text.md", "report.txt.zip", "read.txt.001")),
}

if __name__ == "__main__":
    raise SystemExit(main(CASES))
