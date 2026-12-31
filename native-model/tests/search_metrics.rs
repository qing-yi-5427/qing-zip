//! Run explicitly on an idle machine. The direct search is an untimed oracle.
//! cargo test --release --test search_metrics -- --ignored --nocapture
use qing_model::{Browser, Column, Entry, Scope};
use serde_json::{json, Value};
use std::{hint::black_box, sync::Arc, time::Instant};

const N: usize = 100_000;
const ROUNDS: usize = 101;

fn listing(prefix: impl Fn(usize) -> &'static str) -> Browser {
    let rows = (0..N)
        .map(|i| {
            let key = i * 31033 % N;
            Entry {
                name: format!("{}{key:06}.txt", prefix(key)),
                is_dir: false,
                size: 12,
                size_known: true,
                packed_size: 9,
                encrypted: false,
                modified: String::new(),
                created: String::new(),
                accessed: String::new(),
                method: String::new(),
                crc: String::new(),
                attributes: String::new(),
                comment: String::new(),
            }
        })
        .collect();
    Browser::new(Arc::new(rows))
}

fn measure(view: &Browser, from: &str, to: &str, expected: usize) -> Value {
    let mut direct = view.clone();
    direct.search(to, Scope::Archive);
    let mut wide = view.clone();
    wide.search(from, Scope::Archive);
    assert_eq!(wide.len(), N);
    let query = || {
        let mut next = wide.clone();
        next.search(to, Scope::Archive);
        next
    };
    let warm = query();
    assert_eq!(direct.len(), expected);
    assert_eq!(warm.len(), expected);
    let matches = (0..expected).all(|i| direct.row(i).unwrap().name == warm.row(i).unwrap().name);
    let mut ns = Vec::with_capacity(ROUNDS);
    for _ in 0..ROUNDS {
        let now = Instant::now();
        let next = black_box(query());
        ns.push(now.elapsed().as_nanos() as u64);
        assert_eq!(next.len(), expected);
    }
    json!({"hits":expected,"direct_order":matches,"samples_ns":ns})
}

#[test]
#[ignore = "isolated release performance measurement"]
fn search_narrowing() {
    let mut results = json!({"files":N,"rounds":ROUNDS,"debug":cfg!(debug_assertions)});
    let ascii = listing(|i| if i % 2 == 0 { "Qx-" } else { "Qx_" });
    results["ascii_small"] = measure(&ascii, "q", "qx-000", 500);
    results["ascii_wide"] = measure(&ascii, "q", "qx-", N / 2);
    drop(ascii);
    let chinese = listing(|i| if i % 2 == 0 { "图片-" } else { "图标-" });
    results["chinese_wide"] = measure(&chinese, "图", "图片", N / 2);
    drop(chinese);
    let mut mixed = listing(|i| match i % 4 {
        0 => "Qx-",
        1 => "Qx_",
        _ => "Q中文-",
    });
    results["mixed_name"] = measure(&mixed, "q", "qx", N / 2);
    mixed.sort(Column::Size, true);
    results["mixed_size"] = measure(&mixed, "q", "qx", N / 2);
    println!("{}", results);
    for (case, result) in results.as_object().unwrap() {
        if let Some(value) = result.get("direct_order") {
            assert_eq!(value, true, "{case}");
        }
    }
}
