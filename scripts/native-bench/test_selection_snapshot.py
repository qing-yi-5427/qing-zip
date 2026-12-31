"""The private-desktop reader must not repeat actions or soften mismatches."""
from types import SimpleNamespace as NS
import unittest
from unittest.mock import Mock, patch

from comtypes import COMError

from native_access import Access
from workbench_header import toggle_state
from workbench_list_focus import inspect_selection, item


STALE = -2147220991


def session(*rows):
    # Only mock the UIA return values. No real desktops, handles or clicks.
    cache = NS(Length=len(rows), GetElement=rows.__getitem__)
    api = NS(TreeScope_Children=2, UIA_ProcessIdPropertyId=30002,
             UIA_ControlTypePropertyId=30003, UIA_NamePropertyId=30005,
             UIA_SelectionItemIsSelectedPropertyId=30079,
             UIA_IsSelectionItemPatternAvailablePropertyId=30036)
    ax = NS(api=api, query=object(), hwnd=3, filter=object(), client=Mock(),
            read_fragment=Access.read_fragment, app=Mock(pid=44),
            root=NS(FindAllBuildCache=Mock(return_value=cache)))
    return NS(record={}, ax=ax)


def row(name, value, *, pid=44, available=True):
    return NS(CachedProcessId=pid, CachedControlType=Access.ENTRY, CachedName=name,
              GetCachedPropertyValue={30079: value, 30036: available}.__getitem__)


class SelectionTests(unittest.TestCase):
    def test_one_cache_for_selection(self):
        w = session(row("a", False, pid=77), row("a", True), row("b", False))
        expected = {"a": True, "b": False}
        self.assertEqual(inspect_selection(w, ["a", "b"]), expected)
        self.assertEqual(w.record["selections"], [expected])
        w.ax.root.FindAllBuildCache.assert_called_once()
        w.ax.app.check.assert_called_once_with(3)

    def test_missing_ambiguous_or_unavailable_never_means_unselected(self):
        for rows in [[], [row("a", False, pid=45)], [row("a", 0)],
                     [row("a", False, available=False)], [row("a", True), row("a", True)]]:
            w = session(*rows)
            with self.assertRaises(RuntimeError):
                inspect_selection(w, ["a"])
            self.assertFalse(w.record)
            w.ax.root.FindAllBuildCache.assert_called_once()

    def test_only_invalidated_read_repeated(self):
        result = row("a", True)
        w = session(result)
        query = w.ax.root.FindAllBuildCache
        query.side_effect = [COMError(STALE, "", None), query.return_value]
        with patch("native_access.time.sleep") as pause:
            self.assertIs(item(w, "a"), result)
            pause.assert_called_once_with(.02)
        self.assertEqual(w.record, {"fragment_invalidations": [STALE]})
        self.assertEqual(w.ax.app.check.call_count, 2)

    def test_header_state_after_an_invalidated_snapshot(self):
        node = NS(CachedProcessId=44, CachedName="全选", CachedControlType=50002,
                  GetCachedPropertyValue={30086: 2}.__getitem__)
        w = session(node)
        query = w.ax.root.FindAllBuildCache
        query.side_effect = [COMError(STALE, "", None), query.return_value]
        with patch("native_access.time.sleep"):
            self.assertEqual(toggle_state(w), [("全选", 2)])
        self.assertEqual(w.record["fragment_invalidations"], [STALE])
        self.assertEqual(query.call_count, 2)
        self.assertEqual(w.ax.app.check.call_count, 2)

    def test_expired_or_other_error_immediate_stop(self):
        for hr, elapsed in [(STALE, 1.0), (-2147024891, 0.0)]:
            read = Mock(side_effect=COMError(hr, "", None))
            with (patch("native_access.time.monotonic", side_effect=[0, elapsed]),
                  self.assertRaises(COMError)):
                Access.read_fragment(read)
            read.assert_called_once()


if __name__ == "__main__":
    unittest.main()
