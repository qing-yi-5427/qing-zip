//! Archived directories only. Test exact lookup independently of visible order.
//! No reads of real archives, file operations, UI, or external processes.
//! cargo run --manifest-path native-model/Cargo.toml --release --example tree_metrics -- 31
use qing_model::{Browser, Entry};
use serde_json::{json, Value};
use std::{hint::black_box, sync::Arc, time::Instant};

const N: usize = 100_000;

fn folder(name: String, i: usize) -> Entry {
    Entry {
        name,
        size: (i * 31657 % N) as u64,
        packed_size: (i % 256) as u64,
        size_known: true,
        is_dir: true,
        encrypted: false,
        crc: String::new(),
        modified: String::new(),
        created: String::new(),
        accessed: String::new(),
        method: String::new(),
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
        .map_or(11, |n| n.parse::<usize>().unwrap());
    assert!(rounds > 0);
    let mut report = json!({"directories": N, "rounds": rounds, "debug": cfg!(debug_assertions)});
    for (case, count, group) in [
        ("ascii", N, 0),
        ("zh", N, 0),
        ("nested", N, 1),
        ("groups", N, 1000),
    ] {
        let entries = Arc::new(
            (0..count)
                .map(|i| {
                    let j = (i * 31657) % count;
                    let name = match case {
                        "ascii" => format!("{}-{j:06}/", if j % 2 == 0 { "Zed" } else { "alpha" }),
                        "zh" => format!("{}-{j:06}/", if j % 2 == 0 { "海报" } else { "历史版本" }),
                        _ => format!("group-{:04}/资料-{j:06}/", j % group),
                    };
                    folder(name, i)
                })
                .collect::<Vec<_>>(),
        );
        let view = Browser::new(entries.clone());
        assert_eq!(view.tree_len(), count + group + 1);
        let items = if group == 0 { count } else { group };
        assert_eq!(view.len(), items);
        let stride = 1 + count.checked_div(group).unwrap_or(0);
        let same_order = (0..items).all(|i| {
            let branch = view.tree_row(1 + i * stride).unwrap();
            branch.path == view.row(i).unwrap().name
        });
        let build = measure(rounds, || Browser::new(entries.clone()));
        let lookup = measure(rounds, || {
            let mut observed = 0;
            for entry in entries.iter().step_by(100) {
                let pos = view.tree_position(black_box(&entry.name)).unwrap();
                assert_eq!(view.tree_row(pos).unwrap().path, entry.name);
                observed += 1;
            }
            observed
        });
        let mut result = json!({"build": build, "lookup_1000": lookup, "same_order": same_order});
        if group > 0 {
            result["open"] = measure(rounds, || {
                let mut v = view.clone();
                assert!(v.enter("group-0000/"));
                assert_eq!(v.len(), count / group);
                v
            });
        }
        report[case] = result;
    }
    println!("{report}");
}
