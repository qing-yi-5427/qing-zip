//! A file chosen in a Save dialog must stay the exact output, even if a
//! matching folder appears before publication. Directory targets are a
//! separate contract used by older export callers.
use super::{absolute, existing, no_links};
use std::path::Path;

#[derive(Clone, Copy, PartialEq, Eq)]
enum Destination {
    File,
    FileOrFolder,
}

const OCCUPIED: &str = "目标已存在，未覆盖任何文件";

fn copy_to_new_file(
    path: &str,
    dest: &str,
    mode: Destination,
    copy: impl FnOnce(&Path, &Path) -> Result<(), String>,
) -> Result<String, String> {
    let src = existing(path)?;
    if !src.is_file() {
        return Err("只能复制归档文件".into());
    }
    let mut dst = absolute(dest)?;
    if mode == Destination::FileOrFolder && dst.is_dir() {
        dst.push(src.file_name().ok_or("源文件名无效")?);
    }
    no_links(&dst)?;
    if dst
        .try_exists()
        .map_err(|e| format!("无法核对目标文件。{e}"))?
    {
        return Err(OCCUPIED.into());
    }
    if mode == Destination::File
        && (dest.ends_with(['\\', '/', '.', ' ']) || Path::new(dest).file_name().is_none())
    {
        return Err("请指定新文件的完整名称。".into());
    }
    let parent = dst.parent().ok_or("目标目录无效")?;
    if !parent.is_dir() {
        return Err("目标目录不存在".into());
    }
    no_links(parent)?;
    // The engine pins the source and publishes with replacement disabled.
    // The earlier name check only supplies feedback before any data is copied.
    copy(&src, &dst)?;
    Ok(dst.to_string_lossy().into_owned())
}

pub(crate) fn copy_inner(path: &str, dest: &str) -> Result<String, String> {
    copy_to_new_file(
        path,
        dest,
        Destination::FileOrFolder,
        qzip_core::engine::copy_archive_file,
    )
}

pub(crate) fn copy_inner_file(path: &str, dest: &str) -> Result<String, String> {
    copy_to_new_file(
        path,
        dest,
        Destination::File,
        qzip_core::engine::copy_archive_file,
    )
}

/// Export a working file. A selected folder receives the original file name.
pub fn copy_archive(path: String, dest: String) -> Result<String, String> {
    copy_inner(&path, &dest)
}

/// Export a working file to precisely the new name approved by the user.
pub fn copy_archive_file(path: String, dest: String) -> Result<String, String> {
    copy_inner_file(&path, &dest)
}

fn save_archive(
    path: String,
    dest: String,
    password: Option<String>,
    mode: Destination,
) -> Result<String, String> {
    copy_to_new_file(&path, &dest, mode, |src, dst| {
        qzip_core::engine::save_archive_as(src, dst, password)
    })
}

/// Validate a standalone archive before copying to a new name or a folder.
pub fn save_archive_as(
    path: String,
    dest: String,
    password: Option<String>,
) -> Result<String, String> {
    save_archive(path, dest, password, Destination::FileOrFolder)
}

/// Save As never switches to folder export when its destination has changed.
pub fn save_archive_file_as(
    path: String,
    dest: String,
    password: Option<String>,
) -> Result<String, String> {
    save_archive(path, dest, password, Destination::File)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::{fs, path::PathBuf};

    fn zip(root: &Path) -> PathBuf {
        let file = root.join("评审.txt");
        fs::write(&file, b"ordinary locally generated source").unwrap();
        let source = root.join("原始 package.zip");
        qzip_core::zipfmt::create_zip(
            source.to_str().unwrap(),
            &[file.display().to_string()],
            true,
        )
        .unwrap();
        source
    }

    #[test]
    fn explicit_file_destinations_reject_occupied_names_without_redirecting() {
        let root = tempfile::tempdir().unwrap();
        let source = zip(root.path());
        let original = fs::read(&source).unwrap();
        let file = root.path().join("同名文件.zip");
        let folder = root.path().join("新副本.zip");
        let keep = folder.join("keep.txt");
        fs::write(&file, b"existing file").unwrap();
        fs::create_dir(&folder).unwrap();
        fs::write(&keep, b"existing child").unwrap();

        for dest in [&file, &folder, &source] {
            let from = source.to_str().unwrap();
            let to = dest.to_str().unwrap();
            for response in [
                copy_archive_file(from.into(), to.into()),
                copy_inner_file(from, to),
                save_archive_file_as(from.into(), to.into(), None),
            ] {
                assert_eq!(response.unwrap_err(), "目标已存在，未覆盖任何文件");
            }
        }
        assert_eq!(fs::read(&source).unwrap(), original);
        assert_eq!(fs::read(&file).unwrap(), b"existing file");
        assert_eq!(fs::read(&keep).unwrap(), b"existing child");
        assert_eq!(fs::read_dir(&folder).unwrap().count(), 1);
        assert_eq!(fs::read_dir(root.path()).unwrap().count(), 4);
    }

    #[test]
    fn strict_files_and_legacy_directory_exports_preserve_archive_bytes() {
        let root = tempfile::tempdir().unwrap();
        let source = zip(root.path());
        let original = fs::read(&source).unwrap();
        let from = source.display().to_string();
        for validate in [false, true] {
            let folder = root.path().join(if validate {
                "另存副本"
            } else {
                "复制副本"
            });
            fs::create_dir(&folder).unwrap();
            let export = || {
                let dest = folder.display().to_string();
                if validate {
                    save_archive_as(from.clone(), dest, None)
                } else {
                    copy_archive(from.clone(), dest)
                }
            };
            let legacy = PathBuf::from(export().unwrap());
            assert_eq!(legacy, folder.join(source.file_name().unwrap()));
            assert_eq!(export().unwrap_err(), OCCUPIED);
            assert_eq!(fs::read(&legacy).unwrap(), original);
            let explicit = folder.join("指定 文件名.zip");
            let name = explicit.display().to_string();
            let saved = if validate {
                save_archive_file_as(from.clone(), name, None)
            } else {
                copy_archive_file(from.clone(), name)
            };
            assert_eq!(PathBuf::from(saved.unwrap()), explicit);
            assert_eq!(fs::read(&explicit).unwrap(), original);
            assert_eq!(fs::read_dir(folder).unwrap().count(), 2);
        }
        assert_eq!(fs::read(source).unwrap(), original);
    }

    #[test]
    fn ordinary_working_document_stays_separate_from_volume_export() {
        let root = tempfile::tempdir().unwrap();
        let file = root.path().join("工作副本.001");
        let bytes = b"an ordinary edited document";
        fs::write(&file, bytes).unwrap();
        let source = file.display().to_string();
        let dest = root.path().join("恢复文档.txt").display().to_string();
        let reason = save_archive_file_as(source.clone(), dest.clone(), None).unwrap_err();
        assert!(reason.contains("分卷"));
        assert!(!Path::new(&dest).exists());
        assert_eq!(copy_inner_file(&source, &dest).unwrap(), dest);
        assert_eq!(fs::read(&dest).unwrap(), bytes);
        assert_eq!(fs::read(&file).unwrap(), bytes);
    }
}
