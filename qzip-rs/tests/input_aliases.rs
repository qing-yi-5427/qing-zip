//! Exercise the actual create helper and CLI request boundary with ordinary inputs.
#![cfg(all(windows, target_arch = "x86_64"))]
use serde_json::json;
use std::{
    fs,
    io::Write,
    process::{Command, Stdio},
};

fn request(message: serde_json::Value) -> std::process::Output {
    let mut child = Command::new(env!("CARGO_BIN_EXE_qzip"))
        .arg("json")
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .unwrap();
    child
        .stdin
        .take()
        .unwrap()
        .write_all(message.to_string().as_bytes())
        .unwrap();
    child.wait_with_output().unwrap()
}

#[test]
fn pack_only_selected_branches_with_logical_names() {
    let sandbox = tempfile::tempdir().unwrap();
    let base = sandbox.path();
    let mut inputs = Vec::new();
    let mut aliases = Vec::new();
    for city in ["上海", "北京"] {
        let root = base.join(city).join("photos");
        fs::create_dir_all(root.join("空目录")).unwrap();
        fs::write(root.join("note.txt"), city).unwrap();
        fs::write(root.parent().unwrap().join("private.txt"), "not selected").unwrap();
        inputs.push(root);
        aliases.push(format!("{city}/photos"));
    }
    let quote = base.join("quote.txt");
    fs::write(&quote, b"quote").unwrap();
    inputs.push(quote);
    aliases.push("原始报价.txt".into());
    for (format, ext) in [
        ("zip", "zip"),
        ("7z", "7z"),
        ("tar", "tar"),
        ("tgz", "tar.gz"),
        ("tzst", "tar.zst"),
    ] {
        let output = base.join(format!("bundle.{ext}"));
        let dest = base.join(format);
        let result = request(json!({"operation":"create", "format":format, "path":output,
            "inputs":inputs, "options":{"input_aliases":aliases}}));
        assert!(
            result.status.success(),
            "{format}: {}",
            String::from_utf8_lossy(&result.stderr)
        );
        let result = request(json!({"operation":"extract","path":output,"dest":dest}));
        assert!(
            result.status.success(),
            "{format}: {}",
            String::from_utf8_lossy(&result.stderr)
        );
        assert_eq!(fs::read_dir(&dest).unwrap().count(), 3);
        assert_eq!(fs::read(dest.join("原始报价.txt")).unwrap(), b"quote");
        for city in ["上海", "北京"] {
            let parent = dest.join(city);
            assert_eq!(fs::read_dir(&parent).unwrap().count(), 1);
            assert_eq!(
                fs::read(parent.join("photos/note.txt")).unwrap(),
                city.as_bytes()
            );
            assert!(parent.join("photos/空目录").is_dir());
            assert!(base.join(city).join("private.txt").is_file());
        }
    }
    for format in ["7z", "tar"] {
        let output = inputs[0].join(format!("nested.{format}"));
        let result = request(json!({"operation":"create", "format":format, "path":output,
            "inputs":inputs, "options":{"input_aliases":aliases}}));
        assert!(!result.status.success());
        assert!(!output.exists());
    }
    let output = base.join("password.tar");
    let rejected = request(json!({"operation":"create","format":"tar","path":output,
        "inputs":inputs,"options":{"input_aliases":aliases,"password":"test-only"}}));
    assert!(!rejected.status.success());
    assert!(!output.exists());
}
