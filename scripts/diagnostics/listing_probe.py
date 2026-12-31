"""Additional marks in a disposable Git snapshot, never the working sources."""
from pathlib import Path
import subprocess
import zipfile


# Insert once, before the unique statement. These are stages on different
# threads, not additive costs. A missing boundary fails the diagnostic build.
POINTS = {
    "qzip-gui/src/startup_listing.rs": {
        "let standalone = if zip {": "probe_layout",
        "let Ok(id) = crate::jobs::start_controlled(": "speculate",
    },
    "qzip-rs/src/operations.rs": {
        "// An ordinary open can fall back": "read_request",
        "let archive_revision = r.capture_revision.then(": "revision_ready",
        "let codepage = crate::zip_names::detect(path)": "encoding_start",
        "if policy.restricted() { return engine::list(path, opts); }": "encoding_ready",
    },
    "qzip-rs/src/engine.rs": {
        'let _timer = PhaseTimer::new("list-total");': "engine_start",
        "let (mut log, live_entries) = run_technical_listing_with_directory(": "technical_listing",
        "let mut child = match lifetime {": "spawn_child",
        "let mut capture = if let Some((pipe, spool))": "child_created",
        "let parsed = match capture.as_mut()": "child_exited",
        "if let Some(entries) = live_entries": "technical_complete",
    },
    "qzip-rs/src/engine/directory_capture.rs": {
        "let mut block = vec![0; 128 * 1024];": "reader_ready",
        "let valid = ordinary": "pipe_drained",
        "if valid {": "entries_parsed",
    },
    "qzip-rs/src/engine/browse.rs": {
        "details.encodings = choices": "engine_ready",
        "result.map(|entries| (entries, details))": "browse_ready",
    },
    "native/src/dispatch.rs": {
        "let browser = Browser::new(listing.entries.clone());": "listing_taken",
        "Self { listing, browser }": "browser_ready",
    },
    "native-model/src/archive.rs": {
        "let visible = Arc::new((0..index.tree.len()).collect());": "index_ready",
    },
    "native-model/src/sorting.rs": {
        "let keys = if ascii {": "keys_start",
        "if let Some(keys) = keys {": "keys_ready",
    },
    "native/src/app/navigation.rs": {
        'crate::launch_time::mark("listing_received");': "ui_received",
        "if foreground && conflicts > 0 {": "tab_ready",
    },
    "native/src/app/directory.rs": {
        "let detail = self.tab_mut().and_then(|t| t.selection_detail(cx));": "directory_render",
        "// A keyboard cursor may be unselected": "rows_begin",
    },
}

RECORDER = """
pub mod qing_listing_probe {
    use std::{sync::Mutex, time::Instant};
    static MARKS: Mutex<Vec<(&'static str, Instant)>> = Mutex::new(Vec::new());

    pub fn mark(label: &'static str) {
        let mut marks = MARKS.lock().unwrap();
        if !marks.iter().any(|(k, _)| *k == label) {
            marks.push((label, Instant::now()));
        }
    }
    pub fn mark_after(previous: &str, label: &'static str) {
        let ready = MARKS.lock().unwrap().iter().any(|(k, _)| *k == previous);
        if ready { mark(label); }
    }
    pub fn elapsed(start: Instant) -> Vec<(&'static str, u64)> {
        MARKS.lock().unwrap().iter().map(|(k, t)|
           (*k, t.duration_since(start).as_micros() as u64)).collect()
    }
}
"""


def snapshot(repo, head, folder, sha):
    """Build a separate source tree from the reviewed commit only."""
    roots = ("native", "native-model", "qzip-gui", "qzip-rs")
    extra = "runtime/nanazip/provenance.json"
    archive = folder / "inputs.zip"
    subprocess.run(["git", "archive", "--format=zip", "-o", str(archive), head, "--",
                    *roots, extra], check=True, cwd=repo)
    root = folder / "application"
    root.mkdir()
    with zipfile.ZipFile(archive) as z:
        for item in z.infolist():
            path = Path(item.filename)
            if item.is_dir():
                continue
            if ((path.parts[0] not in roots and path.as_posix() != extra)
                    or path.anchor or ".." in path.parts or ":" in item.filename
                    or (item.external_attr >> 28) == 10):
                raise ValueError(f"Unexpected source {path}")
            z.extract(item, root)
    return root, inject(root, sha)


def inject(root, sha):
    def replace(name, source, target):
        path = root / name
        text = path.read_text(encoding="utf8")
        if text.count(source) != 1:
            raise ValueError(f"Review {name} probe at {source!r}")
        path.write_text(text.replace(source, target), encoding="utf8", newline="\n")

    lib = "qzip-rs/src/lib.rs"
    with (root / lib).open("a", encoding="utf8", newline="\n") as f:
        f.write(RECORDER)
    for name, points in POINTS.items():
        api = "crate" if name.startswith("qzip-rs/") else "qzip_core"
        for anchor, label in points.items():
            replace(name, anchor, f'{api}::qing_listing_probe::mark("{label}");\n{anchor}')

    # This closure runs at paint, after the virtual list supplied its rows.
    ax = "native/src/ui/accessibility.rs"
    start = "frame.borrow_mut().controls.finish();"
    replace(ax, start, f'qzip_core::qing_listing_probe::mark_after("rows_begin", "ax_before");\n{start}')
    end = "                    events.raise();\n                }"
    replace(ax, end, end + '\nqzip_core::qing_listing_probe::mark_after("ax_before", "ax_after");')
    trace = "native/src/launch_time.rs"
    replace(trace, '"marks_us": *marks,', '"marks_us": *marks, "listing_probe_us": '
            'qzip_core::qing_listing_probe::elapsed(t.start),')
    return {name: sha(root / name) for name in (*POINTS, lib, ax, trace)}
