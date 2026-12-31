//! Resolve UI selections against the locked inventory. Only the console's
//! original spelling can identify a member such as "./folder/a" for deletion.
//! Preserve a second inventory of what the candidate must contain: a valid,
//! readable archive alone does not prove that the requested edit took place.
use super::*;

struct Member {
    directory: bool,
    size: Option<u64>,
    crc: String,
    encrypted: bool,
}

struct Item {
    raw: String,
    member: Member,
    change: Change,
}

enum Change {
    Keep,
    Delete,
    Rename(String),
}

pub(super) struct Plan {
    pub(super) arguments: Vec<String>,
    expected: HashMap<String, Member>,
    renamed_from: HashMap<String, String>,
}

fn slash(name: &str) -> String {
    name.trim_end_matches(['/', '\\']).replace('\\', "/")
}

fn key(name: &str) -> Result<String, String> {
    Ok(slash(&normalized_member_name(name)?))
}

// Locate the original spelling of an implicit directory without stripping
// "./" components in the member. All its children must agree on this spelling.
fn raw_root(raw: &str, components: usize) -> &str {
    let mut left = components;
    let mut start = 0;
    for (end, _) in raw.match_indices('/') {
        if &raw[start..end] != "." {
            left -= 1;
            if left == 0 {
                return &raw[..end];
            }
        }
        start = end + 1;
    }
    raw
}

fn select(
    entry: &mut Item,
    source: &mut Option<String>,
    components: usize,
    target: Option<&str>,
) -> Result<(), String> {
    let root = raw_root(&entry.raw, components);
    if source.as_deref().is_some_and(|previous| previous != root) {
        return Err("选中的目录对应多个原始路径，未修改压缩包".into());
    }
    source.get_or_insert_with(|| root.to_owned());
    if target.is_some() && !matches!(entry.change, Change::Keep) {
        return Err("重命名来源相互重叠，未修改压缩包".into());
    }
    entry.change = match target {
        Some(name) => Change::Rename(format!("{name}{}", &entry.raw[root.len()..])),
        None => Change::Delete,
    };
    Ok(())
}

impl Plan {
    pub(super) fn new(
        entries: Vec<Entry>,
        inputs: &[String],
        rename: bool,
        ctl: &JobControl,
    ) -> Result<Self, String> {
        let mut inventory = BTreeMap::new();
        for entry in entries {
            ctl.check()?;
            let name = key(&entry.name)?;
            let item = Item {
                raw: slash(&entry.name),
                member: Member {
                    directory: entry.is_dir,
                    size: entry.size_known.then_some(entry.size),
                    crc: entry.crc,
                    encrypted: entry.encrypted,
                },
                change: Change::Keep,
            };
            if inventory.insert(name, item).is_some() {
                return Err("多个成员对应同一路径，未修改压缩包".into());
            }
        }
        let keys = inputs
            .iter()
            .map(|s| key(s))
            .collect::<Result<Vec<_>, _>>()?;
        validate_update_names(inventory.keys().cloned().collect(), &keys, rename)?;
        let mut arguments = Vec::with_capacity(inputs.len());
        let step = if rename { 2 } else { 1 };
        for (index, pair) in keys.chunks_exact(step).enumerate() {
            ctl.check()?;
            let name = &pair[0];
            let target = pair.get(1).map(String::as_str);
            let mut source = None;
            let components = name.split('/').count();
            let mut file = false;
            if let Some(item) = inventory.get_mut(name) {
                file = !item.member.directory;
                if file && inputs[index * step].ends_with(['/', '\\']) {
                    return Err(format!("archive entry not found: {}", inputs[index * step]));
                }
                select(item, &mut source, components, target)?;
            }
            let prefix = format!("{name}/");
            for (child, item) in inventory.range_mut(prefix.clone()..) {
                if !child.starts_with(&prefix) {
                    break;
                }
                ctl.check()?;
                if file {
                    return Err(format!("文件与目录同名，未修改压缩包：{name}"));
                }
                select(item, &mut source, components, target)?;
            }
            arguments.push(source.ok_or_else(|| format!("archive entry not found: {name}"))?);
            if let Some(target) = target {
                arguments.push(target.to_owned());
            }
        }
        let mut expected = HashMap::with_capacity(inventory.len());
        let mut renamed_from = HashMap::new();
        let mut output_tree = BTreeMap::new();
        for item in inventory.into_values() {
            ctl.check()?;
            let name = match item.change {
                Change::Keep => item.raw,
                Change::Delete => continue,
                Change::Rename(name) => {
                    renamed_from.insert(name.clone(), item.raw);
                    name
                }
            };
            // Include implicit directories, using the same Windows path rules as extraction.
            if rename {
                let path = validate_name(&name)?;
                register_tree_member(&mut output_tree, &path, item.member.directory, 0)
                    .map_err(|_| format!("包内文件与其他路径冲突，未修改压缩包：{name}"))?;
            }
            if expected.insert(name.clone(), item.member).is_some() {
                return Err(format!("rename destination exists: {name}"));
            }
        }
        Ok(Self {
            arguments,
            expected,
            renamed_from,
        })
    }

    // Ordinary ZIP verification already reads each central record and checks
    // the payload CRC. Reuse that walk rather than launching a second listing.
    pub(super) fn matches_zip_member(
        &self,
        name: &str,
        directory: bool,
        size: u64,
        crc: u32,
    ) -> bool {
        self.expected.get(&slash(name)).is_some_and(|old| {
            old.directory == directory
                && !old.encrypted
                && old.size == Some(size)
                && (directory || u32::from_str_radix(&old.crc, 16).ok() == Some(crc))
        })
    }

    pub(super) fn len(&self) -> usize {
        self.expected.len()
    }

    pub(super) fn verify(
        self,
        path: &Path,
        tar_source: Option<&Path>,
        opts: &EngineOptions,
    ) -> Result<(), String> {
        let ctl = control(opts);
        ctl.check()?;
        let entries = list_as_named(path.to_str().ok_or("invalid archive path")?, opts)?;
        let mut expected = self.expected;
        for member in entries {
            ctl.check()?;
            let valid = expected.remove(&slash(&member.name)).is_some_and(|old| {
                old.directory == member.is_dir
                    && old.encrypted == member.encrypted
                    && old
                        .size
                        .is_none_or(|size| member.size_known && size == member.size)
                    && (old.crc.is_empty() || old.crc.eq_ignore_ascii_case(&member.crc))
            });
            if !valid {
                return Err(format!(
                    "编辑结果与预期不符，已保留原压缩包：{}",
                    member.name
                ));
            }
        }
        if let Some(name) = expected.keys().next() {
            return Err(format!("编辑结果缺少预期成员，已保留原压缩包：{name}"));
        }
        if let Some(original) = tar_source {
            verify_tar_payloads(original, path, &self.renamed_from, None, opts, &ctl)?;
        }
        Ok(())
    }
}

// TAR checksums only cover headers. Compare the bytes of retained members,
// including renamed ones, directly against the pinned uncompressed source.
// Deleted members are skipped by seek, with fixed-size buffers for the rest.
pub(super) fn verify_tar_payloads(
    source: &Path,
    candidate: &Path,
    renamed: &HashMap<String, String>,
    additions: Option<&super::add_verify::Plan>,
    opts: &EngineOptions,
    ctl: &JobControl,
) -> Result<(), String> {
    let decode = |bytes: &[u8]| -> Result<String, String> {
        if let Ok(name) = std::str::from_utf8(bytes) {
            if bytes.is_ascii() || opts.codepage.is_none_or(|cp| cp == 65001) {
                return Ok(slash(name));
            }
        }
        crate::util::decode_codepage(bytes, opts.codepage.unwrap_or(1)).map(|name| slash(&name))
    };
    let io = |error: std::io::Error| format!("核对 TAR 内容失败，已保留原压缩包：{error}");
    // Raw PAX extension records may have different names after rewriting.
    // Compare the actual header fields of retained members instead.
    let permissions = |header: &tar::Header| {
        let mut hasher = blake3::Hasher::new();
        for value in [header.username_bytes(), header.groupname_bytes()] {
            let bytes = value.unwrap_or_default();
            hasher.update(&(bytes.len() as u64).to_le_bytes());
            hasher.update(bytes);
        }
        (
            header.mode().ok(),
            header.uid().ok(),
            header.gid().ok(),
            hasher.finalize(),
        )
    };
    let mut source = crate::engine_stream::pin(source)?;
    let mut offsets = HashMap::new();
    {
        let mut archive = tar::Archive::new(std::io::BufReader::new(&*source));
        for entry in archive.entries_with_seek().map_err(io)? {
            ctl.check()?;
            let entry = entry.map_err(io)?;
            let directory = entry.header().entry_type().is_dir();
            if directory && additions.is_none() {
                continue;
            }
            let name = decode(&entry.path_bytes())?;
            if directory && name == "." {
                continue;
            }
            let name = if let Some(plan) = additions {
                let key = path_key(&validate_name(&name)?);
                if !plan.retained(&key) {
                    continue;
                }
                key
            } else {
                name
            };
            if offsets
                .insert(
                    name,
                    (
                        entry.raw_file_position(),
                        entry.size(),
                        permissions(entry.header()),
                    ),
                )
                .is_some()
            {
                return Err("核对 TAR 时发现重名成员，已保留原压缩包".into());
            }
        }
    }
    let candidate = crate::engine_stream::pin(candidate)?;
    let mut archive = tar::Archive::new(std::io::BufReader::new(&*candidate));
    let (mut before, mut after) = (vec![0; 128 * 1024], vec![0; 128 * 1024]);
    for entry in archive.entries_with_seek().map_err(io)? {
        ctl.check()?;
        let mut entry = entry.map_err(io)?;
        let directory = entry.header().entry_type().is_dir();
        if directory && additions.is_none() {
            continue;
        }
        let name = decode(&entry.path_bytes())?;
        if directory && name == "." {
            continue;
        }
        let name = if let Some(plan) = additions {
            let key = path_key(&validate_name(&name)?);
            if !plan.retained(&key) {
                continue;
            }
            key
        } else {
            name
        };
        let old = renamed.get(&name).unwrap_or(&name);
        let (offset, mut remaining, original_permissions) = offsets
            .remove(old)
            .filter(|(_, len, _)| *len == entry.size())
            .ok_or_else(|| format!("无法对应 TAR 成员，已保留原压缩包：{name}"))?;
        if permissions(entry.header()) != original_permissions {
            return Err(format!("TAR 成员权限或属主改变，已保留原压缩包：{name}"));
        }
        if directory {
            continue;
        }
        source.seek(SeekFrom::Start(offset)).map_err(io)?;
        while remaining > 0 {
            ctl.check()?;
            let count = remaining.min(before.len() as u64) as usize;
            source.read_exact(&mut before[..count]).map_err(io)?;
            entry.read_exact(&mut after[..count]).map_err(io)?;
            if before[..count] != after[..count] {
                return Err(format!("TAR 成员内容改变，已保留原压缩包：{name}"));
            }
            remaining -= count as u64;
        }
    }
    Ok(())
}

#[cfg(all(test, windows))]
mod tests {
    use super::*;
    use std::io::Write;

    #[test]
    fn rejects_changed_permissions_of_retained_tar_member() {
        let tmp = tempfile::tempdir().unwrap();
        let path = tmp.path().join("contents.tar");
        let mut builder = tar::Builder::new(File::create(&path).unwrap());
        let mut h = tar::Header::new_gnu();
        h.set_size(3);
        h.set_mode(0o644);
        h.set_uid(410);
        h.set_gid(51);
        h.set_mtime(100);
        builder.append_data(&mut h, "keep", &b"abc"[..]).unwrap();
        drop(builder.into_inner().unwrap());
        let input = tmp.path().join("more");
        fs::write(&input, b"added").unwrap();
        let original = fs::read(&path).unwrap();
        update_modes_tests::AFTER_ENGINE.with(|hook| {
            *hook.borrow_mut() = Some(Box::new(|candidate| {
                let mut bytes = fs::read(candidate).unwrap();
                let pos = tar::Archive::new(&bytes[..])
                    .entries()
                    .unwrap()
                    .map(Result::unwrap)
                    .find(|entry| entry.path_bytes().as_ref() == b"keep")
                    .unwrap()
                    .raw_header_position() as usize;
                let mut header = tar::Header::from_byte_slice(&bytes[pos..pos + 512]).clone();
                header.set_mode(0o777);
                header.set_cksum();
                bytes[pos..pos + 512].copy_from_slice(header.as_bytes());
                fs::write(candidate, bytes).unwrap();
            }));
        });
        let error = update(
            path.to_str().unwrap(),
            "add",
            &[input.to_str().unwrap().into()],
            &EngineOptions::default(),
        )
        .unwrap_err();
        assert!(error.contains("权限或属主"), "{error}");
        assert_eq!(fs::read(path).unwrap(), original);
    }

    #[test]
    fn rejects_same_size_change_to_retained_tar_payload() {
        let tmp = tempfile::tempdir().unwrap();
        let path = tmp.path().join("contents.tar");
        let mut builder = tar::Builder::new(File::create(&path).unwrap());
        for name in ["remove", "keep"] {
            let mut h = tar::Header::new_gnu();
            h.set_size(3);
            h.set_mode(0o644);
            h.set_mtime(0);
            builder.append_data(&mut h, name, &b"abc"[..]).unwrap();
        }
        drop(builder.into_inner().unwrap());
        let original = fs::read(&path).unwrap();
        update_modes_tests::AFTER_ENGINE.with(|hook| {
            *hook.borrow_mut() = Some(Box::new(|candidate| {
                let mut bytes = fs::read(candidate).unwrap();
                assert_eq!(&bytes[512..515], b"abc");
                bytes[512] ^= 1;
                fs::write(candidate, bytes).unwrap();
            }));
        });
        let error = update(
            path.to_str().unwrap(),
            "delete",
            &["remove".into()],
            &EngineOptions::default(),
        )
        .unwrap_err();
        assert!(error.contains("内容改变"), "{error}");
        assert_eq!(fs::read(path).unwrap(), original);
    }

    #[test]
    fn rejects_readable_but_unchanged_candidate_before_commit() {
        let root = tempfile::tempdir().unwrap();
        let archive = root.path().join("test.zip");
        let mut writer = zip::ZipWriter::new(File::create(&archive).unwrap());
        for file in ["first", "second"] {
            writer
                .start_file(file, zip::write::SimpleFileOptions::default())
                .unwrap();
            writer.write_all(file.as_bytes()).unwrap();
        }
        writer.finish().unwrap();
        let original = fs::read(&archive).unwrap();
        for (action, names) in [
            ("delete", vec!["first".into()]),
            ("rename", vec!["first".into(), "new".into()]),
        ] {
            let replacement = original.clone();
            update_modes_tests::AFTER_ENGINE.with(|hook| {
                *hook.borrow_mut() = Some(Box::new(move |candidate| {
                    fs::write(candidate, replacement).unwrap()
                }));
            });
            let error = update(
                archive.to_str().unwrap(),
                action,
                &names,
                &EngineOptions::default(),
            )
            .unwrap_err();
            assert!(error.contains("编辑结果"), "{error}");
            assert_eq!(fs::read(&archive).unwrap(), original);
        }
    }
}
