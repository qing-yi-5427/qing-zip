#![cfg(all(windows, target_pointer_width = "64", target_env = "msvc"))]

use sha2::{Digest, Sha256};
use std::{
    fs,
    io::Write,
    path::Path,
    process::{Command, Output},
    thread,
    time::{Duration, Instant},
};

fn archive(path: &Path) {
    let mut zip = zip::ZipWriter::new(fs::File::create(path).unwrap());
    let stored =
        zip::write::SimpleFileOptions::default().compression_method(zip::CompressionMethod::Stored);
    zip.add_directory("folder/", stored).unwrap();
    for (name, contents) in [
        ("folder/good.txt", b"independent good member".as_slice()),
        ("bad.txt", b"distinct content we can corrupt".as_slice()),
    ] {
        zip.start_file(name, stored).unwrap();
        zip.write_all(contents).unwrap();
    }
    zip.finish().unwrap();
}

fn extract(source: &Path, destination: &Path, extra: &[&str]) -> Output {
    Command::new(env!("CARGO_BIN_EXE_qzip"))
        .env("OPEN_ARCHIVE_PROFILE", "1")
        .arg("extract")
        .arg(source)
        .arg(destination)
        .args(extra)
        .output()
        .unwrap()
}

#[test]
fn verified_selection_and_existing_destination_use_direct_output() {
    let temp = tempfile::tempdir().unwrap();
    let source = temp.path().join("input.zip");
    archive(&source);
    let original = fs::read(&source).unwrap();
    let destination = temp.path().join("existing");
    fs::create_dir(&destination).unwrap();
    fs::write(destination.join("unrelated.txt"), b"preserve").unwrap();
    let result = extract(&source, &destination, &["--include", "folder/good.txt"]);
    let stderr = String::from_utf8_lossy(&result.stderr);
    assert!(
        result.status.success() && stderr.contains("OA_DIRECT_EXTRACT files=1 mode=2"),
        "{stderr}"
    );
    assert_eq!(
        fs::read(destination.join("folder/good.txt")).unwrap(),
        b"independent good member"
    );
    assert_eq!(
        fs::read(destination.join("unrelated.txt")).unwrap(),
        b"preserve"
    );
    assert!(!destination.join("bad.txt").exists());
    assert_eq!(fs::read(source).unwrap(), original);
}

fn stage_cancellation_helpers(root: &Path) {
    if let Some(portable) = std::env::var_os("QING_TEST_SELECTED_ZIP_PORTABLE") {
        let mut portable = zip::ZipArchive::new(fs::File::open(portable).unwrap()).unwrap();
        for index in 0..portable.len() {
            let mut file = portable.by_index(index).unwrap();
            let name = file.name().expect("Invalid portable member name");
            let required = matches!(name.as_ref(), "qzip.exe" | "qzip-worker.exe" | "qing_zip_app.dll")
                || name.starts_with("runtime/nanazip/");
            if file.is_dir() || !required {
                continue;
            }
            let output = root.join(file.enclosed_name().expect("Invalid portable path"));
            fs::create_dir_all(output.parent().unwrap()).unwrap();
            std::io::copy(&mut file, &mut fs::File::create_new(output).unwrap()).unwrap();
        }
    } else {
        fs::copy(env!("CARGO_BIN_EXE_qzip"), root.join("qzip.exe")).unwrap();
        fs::copy(env!("CARGO_BIN_EXE_qzip-worker"), root.join("qzip-worker.exe")).unwrap();
        #[cfg(feature = "shared-app")]
        fs::copy(
            Path::new(env!("CARGO_BIN_EXE_qzip")).with_file_name("qing_zip_app.dll"),
            root.join("qing_zip_app.dll"),
        ).unwrap();
        let runtime = root.join("runtime/nanazip");
        fs::create_dir_all(&runtime).unwrap();
        let bundled = Path::new(env!("CARGO_MANIFEST_DIR")).join("../runtime/nanazip");
        for file in fs::read_dir(bundled).unwrap().map(Result::unwrap) {
            if file.file_type().unwrap().is_file() {
                fs::copy(file.path(), runtime.join(file.file_name())).unwrap();
            }
        }
    }
}

#[test]
fn cancel_selected_zip_verification_rolls_back_the_selected_output() {
    const CHILD: &str = "QING_TEST_SELECTED_ZIP_CANCEL_CHILD";
    if std::env::var_os(CHILD).is_none() {
        let package = tempfile::tempdir().unwrap();
        let host = package.path().join("test-host.exe");
        fs::copy(std::env::current_exe().unwrap(), &host).unwrap();
        stage_cancellation_helpers(package.path());
        let result = Command::new(host)
            .args(["--exact", "cancel_selected_zip_verification_rolls_back_the_selected_output", "--nocapture"])
            .env(CHILD, "1")
            .env("OPEN_ARCHIVE_PROFILE", "1")
            .output()
            .unwrap();
        let stderr = String::from_utf8_lossy(&result.stderr);
        assert!(result.status.success() && stderr.contains("OA_PHASE direct-extract "), "{stderr}");
        let reads = stderr.lines()
            .find_map(|line| line.strip_prefix("OA_DIRECT_ZIP_READ_OPERATIONS "))
            .expect("missing native ZIP worker read counter")
            .parse::<u64>().unwrap();
        // Cancellation follows the 25,001st member. The same worker without
        // the buffer issues tens of thousands of small reads by that point.
        assert!((1..3_000).contains(&reads), "ZIP read-ahead not witnessed: {reads} reads");
        let worker = fs::read(package.path().join("qzip-worker.exe")).unwrap();
        let hash: String = Sha256::digest(worker).iter().map(|byte| format!("{byte:02x}")).collect();
        println!("QING_SELECTED_ZIP_CANCEL_PASS worker={hash} reads={reads}");
        return;
    }

    let directory = tempfile::tempdir().unwrap();
    let source = directory.path().join("ordinary.zip");
    let mut zip = zip::ZipWriter::new(fs::File::create(&source).unwrap());
    let stored = zip::write::SimpleFileOptions::default().compression_method(zip::CompressionMethod::Stored);
    for index in 0..50_000 {
        zip.start_file(format!("file-{index:05}.txt"), stored).unwrap();
        zip.write_all(b"ordinary selected extraction cancellation fixture").unwrap();
    }
    zip.finish().unwrap();
    let source_bytes = fs::read(&source).unwrap();
    let destination = directory.path().join("output");
    fs::create_dir(&destination).unwrap();
    fs::write(destination.join("unrelated.txt"), b"preserve").unwrap();

    let control = qzip_core::engine::JobControl::new();
    let options = qzip_core::engine::EngineOptions {
        selected: vec!["file-25000.txt".into()],
        threads: Some(4),
        control: Some(control.clone()),
        ..Default::default()
    };
    let job_source = source.clone();
    let job_destination = destination.clone();
    let job = thread::spawn(move || {
        qzip_core::engine::extract(
            job_source.to_str().unwrap(), job_destination.to_str().unwrap(), &options,
        )
    });
    let deadline = Instant::now() + Duration::from_secs(20);
    loop {
        let progress = control.snapshot();
        if progress.phase == "decoding" && progress.work.is_some_and(|work| work.items_done == 1) {
            break;
        }
        assert!(!job.is_finished() && Instant::now() < deadline, "selected output was never staged during verification");
        thread::sleep(Duration::from_millis(1));
    }
    // The selection is still private until verification of later members.
    assert!(!destination.join("file-25000.txt").exists());
    // Opening without writing witnesses the retained source lock during decode.
    assert!(fs::File::options().write(true).open(&source).is_err());
    control.cancel();
    assert!(job.join().unwrap().unwrap_err().contains("cancelled"));
    fs::File::options().write(true).open(&source).unwrap();
    assert_eq!(fs::read(&source).unwrap(), source_bytes);
    assert_eq!(fs::read(destination.join("unrelated.txt")).unwrap(), b"preserve");
    assert_eq!(fs::read_dir(&destination).unwrap().count(), 1);
}

#[test]
fn corrupt_unselected_payload_rolls_back_earlier_output_and_preserves_existing_files() {
    let temp = tempfile::tempdir().unwrap();
    let source = temp.path().join("input.zip");
    archive(&source);
    let mut original = fs::read(&source).unwrap();
    let bad = b"distinct content we can corrupt";
    let start = original
        .windows(bad.len())
        .position(|window| window == bad)
        .unwrap();
    original[start] ^= 1;
    fs::write(&source, &original).unwrap();
    let destination = temp.path().join("existing");
    fs::create_dir(&destination).unwrap();
    fs::write(destination.join("unrelated.txt"), b"preserve").unwrap();
    let result = extract(&source, &destination, &["--include", "folder/good.txt"]);
    let stderr = String::from_utf8_lossy(&result.stderr);
    assert!(
        !result.status.success() && stderr.contains("archive CRC verification failed"),
        "{stderr}"
    );
    assert!(!destination.join("folder").exists());
    assert!(!destination.join("bad.txt").exists());
    assert_eq!(
        fs::read(destination.join("unrelated.txt")).unwrap(),
        b"preserve"
    );
    assert_eq!(fs::read(source).unwrap(), original);
}

#[test]
fn direct_batch_mixed_sizes_and_late_crc_failure_preserve_existing_files() {
    let temp = tempfile::tempdir().unwrap();
    let source = temp.path().join("mixed.zip");

    // Hit the item cap first, then the frame byte cap. Interleave a handle-based
    // output with inline members and leave a partial batch for the final flush.
    let mut zip = zip::ZipWriter::new(fs::File::create(&source).unwrap());
    let stored =
        zip::write::SimpleFileOptions::default().compression_method(zip::CompressionMethod::Stored);
    zip.add_directory("nested/", stored).unwrap();
    let small = |i: usize| vec![(i % 251) as u8; if i < 256 { 137 + i } else { 64 * 1024 }];
    let large = vec![0xb3; 600 * 1024];
    for i in 0..292 {
        if i == 260 {
            zip.start_file("large.bin", stored).unwrap();
            zip.write_all(&large).unwrap();
        }
        zip.start_file(format!("nested/item-{i:03}.bin"), stored)
            .unwrap();
        zip.write_all(&small(i)).unwrap();
    }
    zip.start_file("empty.bin", stored).unwrap();
    zip.start_file("tail.txt", stored).unwrap();
    let tail = b"last stored member for the CRC test";
    zip.write_all(tail).unwrap();
    drop(zip.finish().unwrap());

    let mut original = fs::read(&source).unwrap();
    for corrupt in [false, true] {
        let destination = temp.path().join(if corrupt { "damaged" } else { "good" });
        fs::create_dir(&destination).unwrap();
        fs::write(destination.join("unrelated.txt"), b"preserve").unwrap();
        if corrupt {
            let offset = original
                .windows(tail.len())
                .rposition(|v| v == tail)
                .unwrap();
            original[offset] ^= 1;
            fs::write(&source, &original).unwrap();
        }
        let result = extract(&source, &destination, &[]);
        let stderr = String::from_utf8_lossy(&result.stderr);
        if thread::available_parallelism().is_ok_and(|n| n.get() > 1) {
            let batches = stderr.matches("OA_PHASE direct-batch ").count();
            assert!(batches >= if corrupt { 2 } else { 3 }, "{stderr}");
            assert_eq!(
                stderr.matches("OA_PHASE direct-open-output ").count(),
                1,
                "{stderr}"
            );
        }
        assert_eq!(fs::read(&source).unwrap(), original);
        assert_eq!(
            fs::read(destination.join("unrelated.txt")).unwrap(),
            b"preserve"
        );
        if corrupt {
            assert!(
                !result.status.success() && stderr.contains("archive CRC verification failed"),
                "{stderr}"
            );
            assert_eq!(fs::read_dir(&destination).unwrap().count(), 1);
        } else {
            assert!(
                result.status.success() && stderr.contains("OA_DIRECT_EXTRACT files=295 mode=2"),
                "{stderr}"
            );
            assert_eq!(fs::read_dir(&destination).unwrap().count(), 5);
            assert_eq!(
                fs::read_dir(destination.join("nested")).unwrap().count(),
                292
            );
            for i in 0..292 {
                assert_eq!(
                    fs::read(destination.join(format!("nested/item-{i:03}.bin"))).unwrap(),
                    small(i)
                );
            }
            assert_eq!(fs::read(destination.join("large.bin")).unwrap(), large);
            assert!(fs::read(destination.join("empty.bin")).unwrap().is_empty());
            assert_eq!(fs::read(destination.join("tail.txt")).unwrap(), tail);
        }
    }
}

#[test]
fn direct_large_zip_default_and_single_thread_restore_identical_members() {
    let temp = tempfile::tempdir().unwrap();
    let source = temp.path().join("large.zip");
    let mut zip = zip::ZipWriter::new(fs::File::create(&source).unwrap());
    let deflate = zip::write::SimpleFileOptions::default()
        .compression_method(zip::CompressionMethod::Deflated)
        .compression_level(Some(1));
    let payload = |i: u8| vec![i + 1; 2 * 1024 * 1024];
    zip.add_directory("parts/", zip::write::SimpleFileOptions::default())
        .unwrap();
    for i in 0..6 {
        zip.start_file(format!("parts/{i}.bin"), deflate).unwrap();
        zip.write_all(&payload(i)).unwrap();
        for j in 0..48 {
            zip.start_file(format!("parts/{i}-{j}.txt"), deflate).unwrap();
            zip.write_all(&[i, j]).unwrap();
        }
    }
    zip.start_file("empty.txt", deflate).unwrap();
    drop(zip.finish().unwrap());
    let original = fs::read(&source).unwrap();
    for limited in [false, true] {
        let destination = temp.path().join(if limited { "serial" } else { "default" });
        let result = extract(
            &source,
            &destination,
            if limited { &["--threads", "1"] } else { &[] },
        );
        let stderr = String::from_utf8_lossy(&result.stderr);
        assert!(
            result.status.success() && stderr.contains("OA_DIRECT_EXTRACT files=295 mode=2"),
            "{stderr}"
        );
        // One writer can transfer many verified small members per frame.
        // The explicit cap still rules out concurrent writers and decoder lanes.
        assert!(stderr.contains("OA_PHASE direct-batch "), "{stderr}");
        if limited {
            assert!(stderr.contains("OA_DIRECT_WRITERS limit=1 batch=true parallel=false"), "{stderr}");
        }
        let lanes = stderr
            .lines()
            .find_map(|line| line.strip_prefix("OA_DIRECT_LANES "));
        if limited {
            assert!(lanes.is_none(), "{stderr}");
        } else if let Some(count) = lanes {
            assert!(
                (3..=6).contains(&count.parse::<usize>().unwrap()),
                "{stderr}"
            );
            println!("OA_DIRECT_LANES {count}");
        } else {
            // The decoder checks available RAM and CPU count at runtime.
            // Performance runners can require the parallel route explicitly.
            assert!(
                std::env::var_os("QING_TEST_REQUIRE_DIRECT_LANES").is_none(),
                "{stderr}"
            );
            println!("Large ZIP used the resource-limited serial path");
        }
        assert_eq!(fs::read(&source).unwrap(), original);
        assert_eq!(fs::read_dir(&destination).unwrap().count(), 2);
        assert_eq!(fs::read_dir(destination.join("parts")).unwrap().count(), 294);
        for i in 0..6 {
            for j in 0..48 {
                assert_eq!(
                    fs::read(destination.join(format!("parts/{i}-{j}.txt"))).unwrap(),
                    [i, j]
                );
            }
            assert_eq!(
                fs::read(destination.join(format!("parts/{i}.bin"))).unwrap(),
                payload(i)
            );
        }
        assert!(fs::read(destination.join("empty.txt")).unwrap().is_empty());
    }
}

// A different call displacement per file exercises the optional x86 BCJ filter.
fn partition_payload(index: u8) -> Vec<u8> {
    [0xe8, index, 0, 0, 0, 0x90, index, 0x90].repeat(256 * 1024)
}

fn run_fixture_tool(root: &Path, args: &[&str]) -> String {
    let tool = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("..")
        .join(qzip_core::engine::BUNDLED_NANA_DIR)
        .join("NanaZip.Universal.Console.exe");
    let result = Command::new(tool)
        .current_dir(root)
        .env("TEMP", root)
        .env("TMP", root)
        .args(args)
        .output()
        .unwrap();
    assert!(result.status.success(), "{result:?}");
    String::from_utf8(result.stdout).unwrap()
}

fn create_partition_fixture(source: &Path, switches: &[&str]) -> String {
    let root = source.parent().unwrap();
    let input = root.join("payload");
    fs::create_dir_all(input.join("empty-dir")).unwrap();
    fs::write(input.join("empty.txt"), []).unwrap();
    for i in 0..6 {
        fs::write(input.join(format!("{i}.bin")), partition_payload(i)).unwrap();
    }
    let name = source.file_name().unwrap().to_str().unwrap();
    let mut args = vec!["a", "-sccUTF-8", "-mx=3", "-mmt=1"];
    args.extend_from_slice(switches);
    args.extend([name, "payload"]);
    run_fixture_tool(root, &args);
    run_fixture_tool(root, &["l", "-slt", "-sccUTF-8", name])
}

fn verify_partition_fixture(source: &Path, mode: u8, groups: usize, damage: Option<(usize, u8)>) {
    let mut original = fs::read(source).unwrap();
    let destination = source.with_extension("output");
    let result = extract(source, &destination, &[]);
    let stderr = String::from_utf8_lossy(&result.stderr);
    assert!(
        result.status.success() && stderr.contains(&format!("OA_DIRECT_EXTRACT files=7 mode={mode}")),
        "{stderr}"
    );
    let lanes = |log: &str| {
        let observed = log.lines().find_map(|line| {
            line.strip_prefix("OA_DIRECT_LANES ")
                .map(|n| n.parse::<usize>().unwrap())
        });
        if groups == 1 {
            assert!(observed.is_none(), "{log}");
        } else if std::env::var_os("QING_TEST_REQUIRE_DIRECT_LANES").is_some() {
            assert_eq!(observed, Some(groups), "{log}");
        } else if let Some(n) = observed {
            // Low-memory and low-core machines can reduce lanes or stay serial.
            let minimum = if mode == 1 { 2 } else { 3 };
            assert!((minimum..=groups).contains(&n), "{log}");
        }
    };
    lanes(&stderr);
    assert_eq!(fs::read(source).unwrap(), original);
    assert_eq!(fs::read_dir(&destination).unwrap().count(), 1);
    let output = destination.join("payload");
    assert_eq!(fs::read_dir(&output).unwrap().count(), 8);
    assert_eq!(fs::read_dir(output.join("empty-dir")).unwrap().count(), 0);
    assert!(fs::read(output.join("empty.txt")).unwrap().is_empty());
    for i in 0..6 {
        assert_eq!(
            fs::read(output.join(format!("{i}.bin"))).unwrap(),
            partition_payload(i)
        );
    }

    let Some((offset, invalid)) = damage else { return };
    assert_ne!(original[offset], invalid);
    original[offset] = invalid;
    fs::write(source, &original).unwrap();
    let existing = source.with_extension("existing");
    fs::create_dir(&existing).unwrap();
    fs::write(existing.join("prior.txt"), b"preserve").unwrap();
    let result = extract(source, &existing, &[]);
    let stderr = String::from_utf8_lossy(&result.stderr);
    assert!(
        !result.status.success()
            && stderr.contains("OA_PHASE direct-decode-and-publish ")
            && (stderr.contains("archive CRC verification failed")
                || stderr.contains("direct extraction worker failed")),
        "{stderr}"
    );
    lanes(&stderr);
    assert_eq!(fs::read(source).unwrap(), original);
    assert_eq!(fs::read(existing.join("prior.txt")).unwrap(), b"preserve");
    assert_eq!(fs::read_dir(existing).unwrap().count(), 1);
}

#[test]
fn direct_solid_sevenz_partitions_whole_blocks_and_preserves_single_block_decode() {
    for (solid, blocks, bcj) in [("-ms=on", 1, false), ("-ms=2f", 3, false), ("-ms=3f", 2, true)] {
        let temp = tempfile::tempdir().unwrap();
        let source = temp.path().join("solid.7z");
        let mut switches = vec!["-t7z", "-mhc=off", solid];
        if bcj {
            switches.extend(["-m0=BCJ", "-m1=LZMA2:d=1m"]);
        } else {
            switches.push("-m0=LZMA2:d=1m");
        }
        let listing = create_partition_fixture(&source, &switches);
        assert!(listing.lines().any(|s| s.trim() == "Solid = +"), "{listing}");
        assert!(
            listing.lines().any(|s| s.trim() == format!("Blocks = {blocks}")),
            "{listing}"
        );
        if bcj {
            assert!(listing.contains("Method = BCJ LZMA2:"), "{listing}");
        }
        let sizes: Vec<usize> = listing
            .lines()
            .filter_map(|line| line.strip_prefix("Packed Size = ")?.trim().parse().ok())
            .filter(|&n| n > 0)
            .collect();
        assert_eq!(sizes.len(), blocks, "{listing}");
        // The plain next header follows the packed folders. Damage the first
        // LZMA2 control byte of the last folder without touching the manifest.
        let damage = (blocks > 1).then(|| {
            let bytes = fs::read(&source).unwrap();
            let next = u64::from_le_bytes(bytes[12..20].try_into().unwrap()) as usize;
            assert_eq!(next, sizes.iter().sum::<usize>());
            (32 + next - sizes[blocks - 1], 0x7f)
        });
        if bcj {
            let selected = temp.path().join("selection");
            let result = extract(&source, &selected, &["--include", "payload/0.bin"]);
            let log = String::from_utf8_lossy(&result.stderr);
            assert!(result.status.success() && log.contains("OA_DIRECT_EXTRACT files=1 mode=1"), "{log}");
            assert!(!log.contains("OA_DIRECT_LANES"), "{log}");
            assert_eq!(fs::read(selected.join("payload/0.bin")).unwrap(), partition_payload(0));
            assert_eq!(fs::read_dir(selected.join("payload")).unwrap().count(), 1);
        }
        verify_partition_fixture(&source, 1, blocks, damage);
        if bcj {
            // The damaged final block is outside the selection. The decoder
            // must nevertheless check it and roll back the first block.
            let target = temp.path().join("bad-selection");
            fs::create_dir(&target).unwrap();
            let result = extract(&source, &target, &["--include", "payload/0.bin"]);
            let log = String::from_utf8_lossy(&result.stderr);
            assert!(!result.status.success() && log.contains("OA_PHASE direct-commit-output "), "{log}");
            assert_eq!(fs::read_dir(target).unwrap().count(), 0);
        }
    }
}

#[test]
fn direct_deflate64_zip_checks_every_member_and_rolls_back_damage() {
    let temp = tempfile::tempdir().unwrap();
    let source = temp.path().join("deflate64.zip");
    let listing = create_partition_fixture(&source, &["-tzip", "-mm=Deflate64"]);
    assert_eq!(listing.matches("Method = Deflate64").count(), 6, "{listing}");
    let offset = {
        let mut zip = zip::ZipArchive::new(fs::File::open(&source).unwrap()).unwrap();
        let index = zip.index_for_name("payload/5.bin").unwrap();
        let item = zip.by_index_raw(index).unwrap();
        item.data_start().unwrap() as usize
    };
    // BTYPE 3 is reserved. Leave both ZIP headers and the CRC untouched.
    verify_partition_fixture(&source, 2, 6, Some((offset, 0x07)));
}

#[test]
fn selected_zip_methods_verify_unselected_crc_before_success() {
    const KEEP: &str = "payload/00-keep.txt";
    const SKIP: &str = "payload/99-skip.txt";
    for (switch, method) in [
        ("-mm=Deflate64", "Deflate64"),
        ("-mm=BZip2", "BZip2"),
        ("-mm=Deflate", "Deflate:Maximum"),
    ] {
        let temp = tempfile::tempdir().unwrap();
        let root = temp.path();
        let source = root.join("fixture.zip");
        let keep = b"selected member with repeated text\n".repeat(1024);
        let skip = b"unselected member whose CRC still matters\n".repeat(1024);
        fs::create_dir(root.join("payload")).unwrap();
        fs::write(root.join(KEEP), &keep).unwrap();
        fs::write(root.join(SKIP), &skip).unwrap();
        run_fixture_tool(root, &[
            "a", "-sccUTF-8", "-tzip", "-mx=3", "-mmt=1", switch, "fixture.zip", "payload",
        ]);
        let mut original = fs::read(&source).unwrap();
        // Locate both headers by signature and exact member name. These small
        // seekable fixtures carry their CRC in each header, with no descriptor.
        let headers = |name: &str| {
            let find = |magic: &[u8], offset: usize| {
                original.windows(offset + name.len()).position(|w| {
                    w.starts_with(magic) && &w[offset..] == name.as_bytes()
                }).unwrap()
            };
            (find(b"PK\x03\x04", 30), find(b"PK\x01\x02", 46))
        };
        let first = headers(KEEP);
        let last = headers(SKIP);
        assert!(first.0 < last.0 && first.1 < last.1);
        if method == "Deflate:Maximum" {
            // Info-ZIP uses general-purpose bits 1–2 to describe the encoder
            // level. The raw Deflate stream and its integrity data stay valid.
            for (local, central) in [first, last] {
                for offset in [local + 6, central + 8] {
                    original[offset] = (original[offset] & !0x06) | 0x02;
                }
            }
            fs::write(&source, &original).unwrap();
        }
        let listing = run_fixture_tool(root, &["l", "-slt", "-sccUTF-8", "fixture.zip"]);
        let expected = format!("Method = {method}");
        assert_eq!(listing.lines().filter(|s| s.trim() == expected).count(), 2, "{listing}");

        let destination = root.join("output");
        let result = extract(&source, &destination, &["--include", KEEP]);
        let stderr = String::from_utf8_lossy(&result.stderr);
        assert!(
            result.status.success() && stderr.contains("OA_DIRECT_EXTRACT files=1 mode=2"),
            "{method}: {stderr}"
        );
        assert_eq!(fs::read(&source).unwrap(), original);
        assert_eq!(fs::read(destination.join(KEEP)).unwrap(), keep);
        assert_eq!(fs::read_dir(&destination).unwrap().count(), 1);
        assert_eq!(fs::read_dir(destination.join("payload")).unwrap().count(), 1);

        // Keep local and central headers consistent, forcing a real integrity
        // failure when the decoder reaches the later, unselected payload.
        for offset in [last.0 + 14, last.1 + 16] {
            assert_eq!(&original[offset..offset + 4], &crc32fast::hash(&skip).to_le_bytes());
            original[offset] ^= 1;
        }
        fs::write(&source, &original).unwrap();
        let existing = root.join("existing");
        fs::create_dir(&existing).unwrap();
        fs::write(existing.join("prior.txt"), b"preserve").unwrap();
        let result = extract(&source, &existing, &["--include", KEEP]);
        let stderr = String::from_utf8_lossy(&result.stderr);
        assert!(
            !result.status.success()
                && stderr.contains("OA_PHASE direct-commit-output ")
                && stderr.contains("archive CRC verification failed"),
            "{method}: {stderr}"
        );
        assert_eq!(fs::read(&source).unwrap(), original);
        assert_eq!(fs::read(existing.join("prior.txt")).unwrap(), b"preserve");
        assert_eq!(fs::read_dir(existing).unwrap().count(), 1);
    }
}

#[test]
fn direct_batch_cancellation_reaps_writers_before_rollback() {
    const CHILD: &str = "QING_TEST_BATCH_CANCEL_CHILD";
    if std::env::var_os(CHILD).is_none() {
        let package = tempfile::tempdir().unwrap();
        let host = package.path().join("test-host.exe");
        fs::copy(std::env::current_exe().unwrap(), &host).unwrap();
        stage_cancellation_helpers(package.path());
        let result = Command::new(host)
            .args(["--exact", "direct_batch_cancellation_reaps_writers_before_rollback", "--nocapture"])
            .env(CHILD, "1")
            .env("OPEN_ARCHIVE_PROFILE", "1")
            .output()
            .unwrap();
        let err = String::from_utf8_lossy(&result.stderr);
        assert!(result.status.success(), "{err}");
        if thread::available_parallelism().is_ok_and(|n| n.get() > 1) {
            assert!(err.contains("OA_PHASE direct-batch "), "{err}");
        }
        return;
    }
    let temp = tempfile::tempdir().unwrap();
    let source = temp.path().join("cancel.zip");
    let mut zip = zip::ZipWriter::new(fs::File::create(&source).unwrap());
    let stored = zip::write::SimpleFileOptions::default()
        .compression_method(zip::CompressionMethod::Stored);
    for i in 0..1500 {
        zip.start_file(format!("data/{i}.bin"), stored).unwrap();
        zip.write_all(&[12; 1024]).unwrap();
    }
    drop(zip.finish().unwrap());
    let original = fs::read(&source).unwrap();
    let dest = temp.path().join("existing");
    fs::create_dir(&dest).unwrap();
    fs::write(dest.join("prior.txt"), b"preserve").unwrap();
    let ctl = qzip_core::engine::JobControl::new();
    let opts = qzip_core::engine::EngineOptions {
        control: Some(ctl.clone()),
        ..Default::default()
    };
    thread::scope(|scope| {
        let job = scope.spawn(|| qzip_core::engine::extract(
            source.to_str().unwrap(), dest.to_str().unwrap(), &opts
        ));
        let deadline = Instant::now() + Duration::from_secs(20);
        loop {
            let status = ctl.snapshot();
            if status.phase == "decoding" && status.work.is_some_and(|w| w.items_done > 0) {
                break;
            }
            assert!(!job.is_finished() && Instant::now() < deadline, "no output was committed");
            thread::sleep(Duration::from_millis(1));
        }
        ctl.cancel();
        assert!(job.join().unwrap().unwrap_err().contains("cancelled"));
    });
    assert_eq!(fs::read(&source).unwrap(), original);
    assert_eq!(fs::read_dir(&dest).unwrap().count(), 1);
    assert_eq!(fs::read(dest.join("prior.txt")).unwrap(), b"preserve");
}
