use qzip_core::engine::{self, EngineOptions};
use std::{
    fs,
    io::{Read, Write},
    path::Path,
};

const FIXTURE: [(&str, &[u8]); 2] = [
    ("./dir/a.txt", b"remove this"),
    ("./dir/keep.txt", b"keep this"),
];

fn write_posix(archive: &Path, names: &[(&str, &[u8])]) {
    let file = fs::File::create(archive).unwrap();
    if archive.extension().unwrap() == "zip" {
        let mut writer = zip::ZipWriter::new(file);
        for &(name, bytes) in names {
            writer
                .start_file(name, zip::write::SimpleFileOptions::default())
                .unwrap();
            writer.write_all(bytes).unwrap();
        }
        writer.finish().unwrap();
    } else {
        let mut tar = tar::Builder::new(file);
        for &(name, bytes) in names {
            let mut h = tar::Header::new_gnu();
            h.set_mode(0o644);
            h.set_size(bytes.len() as u64);
            h.set_mtime(0);
            // set_path normalizes "./", which is the case under test.
            h.as_old_mut().name[..name.len()].copy_from_slice(name.as_bytes());
            h.set_cksum();
            tar.append(&h, bytes).unwrap();
        }
        tar.finish().unwrap();
    }
}

fn read_posix(archive: &Path) -> Vec<(String, Vec<u8>)> {
    let file = fs::File::open(archive).unwrap();
    let mut result = vec![];
    if archive.extension().unwrap() == "zip" {
        let mut zip = zip::ZipArchive::new(file).unwrap();
        for index in 0..zip.len() {
            let mut member = zip.by_index(index).unwrap();
            let mut bytes = vec![];
            member.read_to_end(&mut bytes).unwrap();
            result.push((member.name().unwrap().into_owned(), bytes));
        }
    } else {
        for e in tar::Archive::new(file).entries().unwrap() {
            let mut e = e.unwrap();
            let mut bytes = vec![];
            e.read_to_end(&mut bytes).unwrap();
            result.push((String::from_utf8(e.path_bytes().to_vec()).unwrap(), bytes));
        }
    }
    result.sort();
    result
}

#[test]
fn posix_original_and_display_names_edit_the_same_members() {
    let tmp = tempfile::tempdir().unwrap();
    let opts = EngineOptions::default();
    for ext in ["zip", "tar"] {
        let archive = tmp.path().join(format!("sample.{ext}"));
        let path = archive.to_str().unwrap();
        for source in ["./dir/a.txt", "dir/a.txt"] {
            write_posix(&archive, &FIXTURE);
            assert_eq!(read_posix(&archive)[0].0, "./dir/a.txt");
            engine::update(path, "delete", &[source.into()], &opts).unwrap();
            assert_eq!(
                read_posix(&archive),
                [("./dir/keep.txt".into(), b"keep this".to_vec())]
            );
        }
        write_posix(&archive, &FIXTURE);
        engine::update(path, "rename", &["dir/".into(), "new/".into()], &opts).unwrap();
        assert_eq!(
            read_posix(&archive),
            [
                ("new/a.txt".into(), b"remove this".to_vec()),
                ("new/keep.txt".into(), b"keep this".to_vec()),
            ]
        );
        write_posix(&archive, &[("./dir/a", b"x"), ("dir/a", b"y")]);
        let before = fs::read(path).unwrap();
        assert!(engine::update(path, "delete", &["dir/a".into()], &opts).is_err());
        assert_eq!(fs::read(path).unwrap(), before);
    }
}

#[test]
fn trailing_slash_identifies_empty_and_populated_directories() {
    let tmp = tempfile::tempdir().unwrap();
    let base = tmp.path().join("照片");
    fs::create_dir_all(base.join("空目录")).unwrap();
    fs::create_dir_all(base.join("资料")).unwrap();
    fs::write(base.join("资料/a.txt"), b"inside").unwrap();
    fs::write(base.join("keep.txt"), b"preserved").unwrap();
    let opts = EngineOptions::default();
    for format in ["zip", "7z", "tar"] {
        let path = tmp
            .path()
            .join(format!("test.{format}"))
            .display()
            .to_string();
        engine::create(&path, &[base.display().to_string()], format, &opts).unwrap();
        for dir in ["空目录", "资料"] {
            engine::update(
                &path,
                "rename",
                &[format!("照片/{dir}/"), "照片/新名称".into()],
                &opts,
            )
            .unwrap();
            let listed = engine::list(&path, &opts).unwrap();
            assert!(listed
                .iter()
                .any(|e| e.is_dir
                    && e.name.replace('\\', "/").trim_end_matches('/') == "照片/新名称"));
            if dir == "资料" {
                assert_eq!(
                    engine::preview(&path, "照片/新名称/a.txt", &opts).unwrap(),
                    b"inside"
                );
            }
            engine::update(&path, "delete", &["照片/新名称/".into()], &opts).unwrap();
            assert!(engine::list(&path, &opts)
                .unwrap()
                .iter()
                .all(|e| !e.name.contains("新名称")));
        }
        assert_eq!(
            engine::preview(&path, "照片/keep.txt", &opts).unwrap(),
            b"preserved"
        );
    }
}

#[test]
fn rename_cannot_turn_an_existing_file_into_an_implicit_directory() {
    let tmp = tempfile::tempdir().unwrap();
    for ext in ["zip", "tar"] {
        let archive = tmp.path().join(format!("conflict.{ext}"));
        write_posix(&archive, &[("file.txt", b"f"), ("./dir/keep.txt", b"k")]);
        let before = fs::read(&archive).unwrap();
        for (from, to) in [
            ("file.txt", "dir"),
            ("file.txt", "DIR"),
            ("dir/keep.txt", "File.txt/nested.txt"),
        ] {
            let failure = engine::update(
                archive.to_str().unwrap(),
                "rename",
                &[from.into(), to.into()],
                &EngineOptions::default(),
            )
            .unwrap_err();
            assert!(failure.contains("冲突"), "{failure}");
            assert_eq!(fs::read(&archive).unwrap(), before);
        }
    }
}
