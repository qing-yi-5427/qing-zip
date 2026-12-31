//! Fixed-arity commands must reject extra paths before any file operation.
use std::{fs, process::Command};

#[test]
fn surplus_paths_do_not_publish_or_replace_files() {
    let root = tempfile::tempdir().unwrap();
    let run = |args: &[&str]| {
        Command::new(env!("CARGO_BIN_EXE_qzip"))
            .current_dir(root.path())
            .args(args)
            .output()
            .unwrap()
    };
    let file = |s: &str| root.path().join(s);
    fs::write(file("doc.txt"), b"original").unwrap();
    fs::write(file("next.txt"), b"next").unwrap();
    assert!(run(&[
        "create",
        "sample.zip",
        "doc.txt",
        "next.txt",
        "--format",
        "zip"
    ])
    .status
    .success());
    let bytes = fs::read(file("sample.zip")).unwrap();
    fs::create_dir(file("My")).unwrap();
    fs::write(file("My/doc.txt"), b"keep").unwrap();
    for args in [
        &[
            "extract",
            "sample.zip",
            "My",
            "Files",
            "--overwrite",
            "overwrite",
        ][..],
        &[
            "extract",
            "--include",
            "doc.txt",
            "--",
            "sample.zip",
            "other",
            "folder",
        ],
        &["list", "sample.zip", "ignored.zip"],
        &["test", "sample.zip", "ignored.zip"],
        &["repair", "sample.zip", "target.zip", "ignored"],
        &["preview", "sample.zip", "doc.txt", "next.txt"],
        &["capabilities", "unexpected"],
        &["json", "one.json", "two.json"],
    ] {
        let output = run(args);
        assert_eq!(output.status.code(), Some(1), "{args:?}");
        assert!(output.stdout.is_empty());
        let error = String::from_utf8(output.stderr).unwrap();
        assert!(
            error.contains(if args[0] == "json" {
                "at most one request file"
            } else {
                "too many positional arguments"
            }),
            "{error}"
        );
    }
    assert_eq!(fs::read(file("My/doc.txt")).unwrap(), b"keep");
    assert!(!file("My/next.txt").try_exists().unwrap());
    assert!(!file("other").try_exists().unwrap());
    assert!(!file("target.zip").try_exists().unwrap());
    assert_eq!(fs::read(file("sample.zip")).unwrap(), bytes);
    assert!(run(&[
        "extract",
        "--include",
        "doc.txt",
        "--",
        "sample.zip",
        "My Files"
    ])
    .status
    .success());
    assert_eq!(fs::read(file("My Files/doc.txt")).unwrap(), b"original");
    assert!(!file("My Files/next.txt").try_exists().unwrap());
}
