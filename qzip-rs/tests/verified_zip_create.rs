#![cfg(windows)]

use qzip_core::engine::{self, EngineOptions, JobControl};
use std::{
    fs,
    io::Write,
    path::Path,
    process::Command,
    thread,
    time::{Duration, Instant},
};

/// The library normally finds the authored worker beside the GUI or CLI.
/// Place this test host and the actual worker together in a private test package.
#[test]
fn regular_create_reports_progress_and_cancels_without_publication() {
    const CHILD: &str = "QING_TEST_PACKAGED_ZIP_CONTROL";
    if std::env::var_os(CHILD).is_none() {
        for with_helper in [false, true] {
        let package = tempfile::tempdir().unwrap();
        let host = package.path().join("test-host.exe");
        fs::copy(std::env::current_exe().unwrap(), &host).unwrap();
        fs::copy(env!("CARGO_BIN_EXE_qzip"), package.path().join("qzip.exe")).unwrap();
        if with_helper {
            fs::copy(env!("CARGO_BIN_EXE_qzip-worker"), package.path().join("qzip-worker.exe")).unwrap();
        }
        let result = Command::new(host)
            .args([
                "--exact",
                "regular_create_reports_progress_and_cancels_without_publication",
                "--nocapture",
            ])
            .env(CHILD, "1")
            .env("OPEN_ARCHIVE_PROFILE", "1")
            .output()
            .unwrap();
        let errors = String::from_utf8_lossy(&result.stderr);
        assert!(result.status.success(), "{errors}");
        assert!(
            errors.contains("OA_CREATE_WORKER status=complete"),
            "{errors}"
        );
        if std::env::var_os("QING_REPORT_CANCEL_TIMINGS").is_some() {
            let output = String::from_utf8_lossy(&result.stdout);
            let timing = output
                .lines()
                .find(|line| line.starts_with("QING_CANCEL "))
                .expect("expected timing from the child process");
            println!("{timing}");
        }
        }
        return;
    }
    let tmp = tempfile::tempdir().unwrap();
    let src = tmp.path().join("source");
    fs::create_dir(&src).unwrap();
    for n in 0..2048 {
        fs::write(src.join(format!("z{n:04}.txt")), b"entry").unwrap();
    }
    let file = src.join("payload.bin");
    let mut writer = fs::File::create(&file).unwrap();
    let mut buf = [0u8; 65536];
    let mut state = 7u32;
    for b in &mut buf {
        state ^= state << 13;
        state ^= state >> 17;
        state ^= state << 5;
        *b = state as u8;
    }
    for _ in 0..256 {
        writer.write_all(&buf).unwrap();
    }
    drop(writer);
    let target = tmp.path().join("cancel.zip");
    let control = JobControl::new();
    let stringify = |p: &Path| p.to_str().unwrap().to_owned();
    let output = stringify(&target);
    let inputs = vec![stringify(&src)];
    let token = control.clone();
    let inputs_copy = inputs.clone();
    let job = thread::spawn(move || {
        engine::create_with_control(
            &output,
            &inputs_copy,
            "zip",
            &EngineOptions {
                level: Some(9),
                threads: Some(1),
                ..Default::default()
            },
            &token,
        )
    });
    let deadline = Instant::now() + Duration::from_secs(30);
    loop {
        let state = control.snapshot();
        if state.phase == "compressing" && state.percent.is_some() {
            break;
        }
        assert!(
            !job.is_finished() && Instant::now() < deadline,
            "no running native progress"
        );
        thread::sleep(Duration::from_millis(2));
    }
    let helper = std::env::current_exe().unwrap().with_file_name("qzip-worker.exe");
    if helper.exists() {
        // The small image remains pinned while the acknowledged worker encodes.
        assert!(fs::File::options().write(true).open(&helper).is_err());
    }
    let progress = control.snapshot();
    let cancel_started = Instant::now();
    control.cancel();
    assert!(job.join().unwrap().unwrap_err().contains("cancelled"));
    let cancel_ms = cancel_started.elapsed().as_secs_f64() * 1000.0;
    assert!(!target.exists());
    assert!(!fs::read_dir(tmp.path()).unwrap().any(|e| e
        .unwrap()
        .file_name()
        .to_string_lossy()
        .starts_with(".qing-zip-create-")));
    if helper.exists() {
        // This helper is a private ordinary copy created by the test host.
        fs::File::options().write(true).open(&helper).unwrap();
    }
    if std::env::var_os("QING_REPORT_CANCEL_TIMINGS").is_some() {
        println!("QING_CANCEL {}", serde_json::json!({
            "adjacent_worker": helper.exists(),
            "phase": progress.phase,
            "percent": progress.percent,
            "cancel_ms": cancel_ms,
            "target_absent": true,
            "staging_absent": true,
            "worker_file_released": helper.exists().then_some(true),
        }));
    }
    fs::write(&file, b"after cancellation").unwrap();
    let new = JobControl::new();
    engine::create_with_control(
        &stringify(&target),
        &inputs,
        "zip",
        &Default::default(),
        &new,
    )
    .unwrap();
    assert_eq!(new.snapshot().percent, Some(100));
    engine::test(&stringify(&target), &Default::default()).unwrap();
}
