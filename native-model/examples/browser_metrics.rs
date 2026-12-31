//! Release-only model benchmark. No disk, archive decoding, GPU or UI timing.
//! cargo run --manifest-path native-model/Cargo.toml --release --example browser_metrics -- 101
use qing_model::{Browser, Column, Entry, Scope};
use serde_json::{json, Value};
use std::{hint::black_box, sync::Arc, time::Instant};

const N: usize = 100_000;

fn file(name: String, i: usize) -> Entry {
    Entry {
        name,
        size: (i * 31657 % N) as u64,
        packed_size: (i % 256) as u64,
        size_known: true,
        is_dir: false,
        encrypted: false,
        crc: String::new(),
        modified: "2026-01-01 00:00:00Z".into(),
        created: String::new(),
        accessed: String::new(),
        method: "Deflate".into(),
        comment: String::new(),
        attributes: String::new(),
    }
}

fn measure<T>(rounds: usize, mut operation: impl FnMut() -> T) -> Value {
    black_box(operation());
    let mut samples = Vec::new();
    for _ in 0..rounds {
        let start = Instant::now();
        let output = black_box(operation());
        samples.push(start.elapsed().as_nanos() as u64);
        drop(output);
    }
    let mut ordered = samples.clone();
    ordered.sort_unstable();
    let ms = |p: usize| ordered[(rounds * p).div_ceil(100) - 1] as f64 / 1_000_000.;
    json!({"median_ms":ms(50), "p95_ms":ms(95), "p99_ms":ms(99), "max_ms":ms(100), "samples_ns":samples})
}

fn main() {
    let rounds = std::env::args()
        .nth(1)
        .map_or(31, |value| value.parse::<usize>().unwrap());
    assert!(rounds > 0);
    let mut report = json!({"rounds":rounds,"files":N,"debug":cfg!(debug_assertions)});
    // Same path distribution as scripts/benchmark-archive-browse.py.
    let archive: Arc<Vec<_>> = Arc::new(
        (0..N)
            .map(|i| {
                let name = if i == N / 2 - 1 {
                    "wide/target-needle.txt".to_owned()
                } else if i < N / 2 {
                    format!("wide/member-{i:06}.txt")
                } else {
                    format!("group-{:03}/nested/member-{i:06}.txt", i / 500)
                };
                file(name, i)
            })
            .collect(),
    );
    report["index"] = measure(rounds, || Browser::new(archive.clone()));
    let view = Browser::new(archive);
    assert_eq!(view.file_count(), N);
    report["snapshot"] = measure(rounds, || view.clone());
    report["wide"] = measure(rounds, || {
        let mut s = view.clone();
        assert!(s.enter("wide/"));
        assert_eq!(s.len(), N / 2);
        s
    });
    report["needle"] = measure(rounds, || {
        let mut s = view.clone();
        s.search("NEEDLE", Scope::Archive);
        assert_eq!(s.len(), 1);
        s
    });
    report["flat"] = measure(rounds, || {
        let mut s = view.clone();
        s.set_flat(true);
        assert_eq!(s.len(), N + 201);
        s
    });
    let mut flat = view.clone();
    flat.set_flat(true);
    report["sort_size"] = measure(rounds, || {
        let mut s = flat.clone();
        s.sort(Column::Size, true);
        assert_eq!(s.row(201).unwrap().size, Some((N - 1) as u64));
        s
    });
    report["range"] = measure(rounds, || {
        let mut s = flat.clone();
        s.select(123, false, false);
        s.select(N, false, true);
        assert_eq!(s.selection_len(), N - 122);
        s
    });
    report["viewport"] = measure(rounds, || {
        for index in 72_390..72_438 {
            black_box(flat.row(index).unwrap());
            black_box(flat.selected(index));
        }
    });
    report["broad_search"] = measure(rounds, || {
        let mut s = view.clone();
        s.search("member-", Scope::Archive);
        assert_eq!(s.len(), N - 1);
        s
    });
    let mut broad = view.clone();
    broad.search("member-", Scope::Archive);
    report["narrow_search"] = measure(rounds, || {
        let mut s = broad.clone();
        s.search("member-0001", Scope::Archive);
        assert_eq!(s.len(), 100);
        s
    });
    let tree = Browser::new(Arc::new(
        (0..N / 5)
            .map(|i| file(format!("folder{i:05}/nested/item.txt"), i))
            .collect(),
    ));
    assert_eq!(tree.tree_len(), 40_001);
    report["tree_collapse"] = measure(rounds, || {
        let mut s = tree.clone();
        assert!(s.toggle_tree("folder00000/"));
        assert_eq!(s.tree_len(), 40_000);
        s
    });
    drop((tree, flat, broad, view));
    let tree = Browser::new(Arc::new(
        (0..N / 2)
            .map(|i| file(format!("group-{i:05}/nested/item.txt"), i))
            .collect(),
    ));
    assert_eq!(tree.tree_len(), N + 1);
    report["tree_root_collapse"] = measure(rounds, || {
        let mut s = tree.clone();
        assert!(s.toggle_tree(""));
        assert_eq!(s.tree_len(), 1);
        s
    });
    let mut collapsed = tree.clone();
    assert!(collapsed.toggle_tree(""));
    report["tree_root_expand"] = measure(rounds, || {
        let mut s = collapsed.clone();
        assert!(s.toggle_tree(""));
        assert_eq!(s.tree_len(), N + 1);
        assert_eq!(s.tree_row(N).unwrap().path, "group-49999/nested/");
        s
    });
    drop((tree, collapsed));
    let chinese: Arc<Vec<_>> = Arc::new(
        (0..N)
            .map(|i| {
                let number = i * 31033 % N;
                file(format!("图片-{number:06}.jpg"), number)
            })
            .collect(),
    );
    report["chinese_root_shuffled"] = measure(rounds, || Browser::new(chinese.clone()));
    let view = Browser::new(chinese);
    report["chinese_search"] = measure(rounds, || {
        let mut s = view.clone();
        s.search("图片-0001", Scope::Archive);
        assert_eq!(s.len(), 100);
        s
    });
    report["chinese_broad"] = measure(rounds, || {
        let mut s = view.clone();
        s.search("图片-", Scope::Archive);
        assert_eq!(s.len(), N);
        s
    });
    report["chinese_partial"] = measure(rounds, || {
        let mut s = view.clone();
        s.search("1", Scope::Archive);
        assert_eq!(s.len(), N - 9usize.pow(5));
        s
    });
    report["chinese_reverse"] = measure(rounds, || {
        let mut s = view.clone();
        s.select(0, false, false);
        s.sort(Column::Name, true);
        assert_eq!(s.cursor(), Some(N - 1));
        assert!(s.selected(N - 1));
        s
    });
    println!("{}", serde_json::to_string(&report).unwrap());
}
