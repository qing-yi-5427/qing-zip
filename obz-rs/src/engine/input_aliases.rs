//! Creation-only logical names. The source handle and every filesystem lookup
//! remain rooted at the selected input, even when adding a virtual parent.
use super::*;

pub(super) fn validate(inputs: &[String], aliases: &[String]) -> Result<(), String> {
    if aliases.is_empty() {
        return Ok(());
    }
    if aliases.len() != inputs.len() {
        return Err("来源与包内名称数量不一致。".into());
    }
    let mut members = HashSet::new();
    let mut folders = HashSet::new();
    for alias in aliases {
        if alias.contains('\\')
            || alias.ends_with('/')
            || alias.split('/').count() > 2
            || alias.split('/').any(|s| s.encode_utf16().count() > 255)
        {
            return Err("包内名称只允许文件名或上一级目录和文件名。".into());
        }
        crate::extract::relative_path(alias)?;
        let key = alias.to_lowercase();
        if let Some((parent, _)) = key.split_once('/') {
            if members.contains(parent) {
                return Err(format!("包内目录与来源名称冲突：{parent}"));
            }
            folders.insert(parent.to_owned());
        }
        if folders.contains(&key) || !members.insert(key) {
            return Err(format!("包内名称冲突：{alias}"));
        }
    }
    Ok(())
}

// For projected roots only: build a PAX stream directly from the same pinned
// snapshot used for ZIP. No sibling enumeration, renamed copies or links.
#[cfg(windows)]
pub(super) fn encode_tar(
    paths: &[PathBuf],
    opts: &EngineOptions,
    output: File,
    parent: &Path,
) -> Result<(), String> {
    use std::io::Write;
    use std::os::windows::fs::FileExt;

    struct PinnedReader<'a>(&'a File, &'a JobControl, u64);
    impl Read for PinnedReader<'_> {
        fn read(&mut self, bytes: &mut [u8]) -> std::io::Result<usize> {
            self.1.check().map_err(std::io::Error::other)?;
            let read = self.0.seek_read(bytes, self.2)?;
            self.2 += read as u64;
            Ok(read)
        }
    }
    let ctl = control(opts);
    let stage = create_input::prepare(paths, parent, opts, &ctl)?;
    let mut archive = tar::Builder::new(std::io::BufWriter::with_capacity(256 * 1024, output));
    let mut seen = HashSet::new();
    for (index, (relative, handle, meta)) in stage.projected_members().enumerate() {
        ctl.check()?;
        let mut name = relative
            .to_str()
            .ok_or("来源名称不是有效 Unicode")?
            .replace('\\', "/");
        crate::extract::relative_path(&name)?;
        if !seen.insert(name.to_lowercase()) {
            return Err(format!("包内名称冲突：{name}"));
        }
        let mut header = tar::Header::new_ustar();
        header.set_metadata(meta);
        if meta.is_dir() {
            name.push('/');
            header.set_size(0);
            header.set_entry_type(tar::EntryType::Directory);
        }
        if !name.is_ascii() || name.len() > 99 {
            archive
                .append_pax_extensions([("path", name.as_bytes())])
                .map_err(|e| e.to_string())?;
            header
                .set_path(format!("PaxEntry-{index}"))
                .map_err(|e| e.to_string())?;
        } else {
            header.as_old_mut().name[..name.len()].copy_from_slice(name.as_bytes());
        }
        header.set_cksum();
        if meta.is_dir() {
            archive
                .append(&header, std::io::empty())
                .map_err(|e| e.to_string())?;
        } else {
            let mut reader = PinnedReader(handle, &ctl, 0);
            archive
                .append(&header, &mut reader)
                .map_err(|e| e.to_string())?;
            if reader.2 != meta.len() {
                return Err("压缩时来源大小发生变化。".into());
            }
        }
    }
    archive
        .into_inner()
        .and_then(|mut w| w.flush())
        .map_err(|e| e.to_string())?;
    stage.verify(&ctl)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn projected_members_cannot_escape_or_shadow_sources() {
        let inputs = vec!["a".to_owned(), "b".to_owned()];
        assert!(validate(&inputs, &["北京/photos".into(), "上海/photos".into()]).is_ok());
        for (a, b) in [
            ("photos", "Photos"),
            ("../a", "b"),
            ("a", "A/b"),
            ("A/b", "a"),
            ("a/b/c", "d"),
            ("a/", "b"),
            ("a\\b", "c"),
            ("a", "NUL"),
        ] {
            assert!(validate(&inputs, &[a.into(), b.into()]).is_err(), "{a} {b}");
        }
        assert!(validate(&inputs, &["a".into()]).is_err());
    }

    #[cfg(windows)]
    #[test]
    fn projected_tar_only_contains_selected_branches() {
        let work = tempfile::tempdir().unwrap();
        let mut inputs = Vec::new();
        let mut opts = EngineOptions::default();
        for city in ["北京", "上海"] {
            let parent = work.path().join(city);
            let root = parent.join("photos");
            std::fs::create_dir_all(root.join("空目录")).unwrap();
            std::fs::write(parent.join("unselected"), b"sibling").unwrap();
            std::fs::write(root.join("note"), city.as_bytes()).unwrap();
            inputs.push(root.display().to_string());
            opts.input_aliases.push(format!("{city}/photos"));
        }
        let file = work.path().join("projected.tar");
        create(file.to_str().unwrap(), &inputs, "tar", &opts).unwrap();
        let mut archive = tar::Archive::new(File::open(file).unwrap());
        let mut entries = HashMap::new();
        for member in archive.entries().unwrap() {
            let mut member = member.unwrap();
            let name = String::from_utf8(member.path_bytes().into_owned()).unwrap();
            let mut body = Vec::new();
            member.read_to_end(&mut body).unwrap();
            entries.insert(name, body);
        }
        assert_eq!(entries.len(), 6);
        for city in ["北京", "上海"] {
            assert_eq!(entries[&format!("{city}/photos/note")], city.as_bytes());
            assert!(entries.contains_key(&format!("{city}/photos/空目录/")));
        }
    }
}
