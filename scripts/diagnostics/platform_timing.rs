//! Internal Windows timing marks for a separately compiled diagnostic copy.
use std::{cell::RefCell, env, ffi::OsStr, fs, io::Write, time::Instant};

thread_local! {
    static STEPS: RefCell<Vec<(&'static str, Instant)>> = const { RefCell::new(Vec::new()) };
}

pub(crate) fn mark(name: &'static str) {
    STEPS.with_borrow_mut(|rows| {
        if !rows.iter().any(|(seen, _)| *seen == name) {
            rows.push((name, Instant::now()));
        }
    })
}

pub(crate) fn finish() {
    if !["QING_ZIP_ISOLATED", "QING_ZIP_LAUNCH_TIMES"]
        .iter()
        .all(|key| env::var_os(key).as_deref() == Some(OsStr::new("1")))
    {
        return;
    }
    let temp = env::temp_dir();
    let Some(root) = temp.parent() else { return };
    if !temp.is_absolute()
        || temp != root.join("temp")
        || !fs::read(root.join(".qing-bench")).is_ok_and(|s| s == b"isolated-v1")
    {
        return;
    }
    let report = temp.join(format!("platform-{}.tsv", std::process::id()));
    STEPS.with_borrow(|rows| {
        let Some((_, start)) = rows.first() else {
            return;
        };
        let mut text = String::new();
        for (label, tick) in rows {
            let micros = tick.duration_since(*start).as_micros();
            text.push_str(&format!("{label}\t{micros}\n"));
        }
        if let Ok(mut file) = fs::File::create_new(report) {
            let _ = file.write_all(text.as_bytes());
        }
    });
}
