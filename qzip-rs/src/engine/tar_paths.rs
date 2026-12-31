//! Portable TAR paths for creation and transactional edits.
use super::*;
use std::io::Write;

// The console writes GNU TAR member names as UTF-8 bytes without an encoding
// marker. Windows bsdtar interprets those bytes in the active ANSI codepage.
// Accept our own GNU writer's output, or an edit candidate checked below.
// Source enumeration, modes, timestamps and TAR policy stay with the engine.
type MemberTimes = std::collections::HashMap<String, Vec<(String, Vec<u8>)>>;

fn write_portable_headers(
    input: File,
    output: File,
    ctl: &JobControl,
    restore: &MemberTimes,
) -> std::io::Result<()> {
    struct CheckedInput<'a>(File, &'a JobControl);
    impl Read for CheckedInput<'_> {
        fn read(&mut self, buffer: &mut [u8]) -> std::io::Result<usize> {
            self.1.check().map_err(std::io::Error::other)?;
            self.0.read(buffer)
        }
    }
    let mut source = tar::Archive::new(std::io::BufReader::with_capacity(
        256 * 1024,
        CheckedInput(input, ctl),
    ));
    let mut target = tar::Builder::new(std::io::BufWriter::with_capacity(256 * 1024, output));
    for (index, entry) in source.entries()?.enumerate() {
        let mut entry = entry?;
        let mut extensions = Vec::new();
        if let Some(fields) = entry.pax_extensions()? {
            for field in fields {
                let field = field?;
                if field.key_bytes() != b"path" {
                    extensions.push((
                        std::str::from_utf8(field.key_bytes())
                            .map_err(std::io::Error::other)?
                            .to_owned(),
                        field.value_bytes().to_vec(),
                    ));
                }
            }
        }
        let path = entry.path_bytes();
        let mut header = entry.header().clone();
        if !restore.is_empty() {
            let name = std::str::from_utf8(&path)
                .map_err(std::io::Error::other)?
                .trim_end_matches('/');
            if let Some(times) = restore.get(name) {
                extensions.retain(|(key, _)| !matches!(key.as_str(), "mtime" | "ctime" | "atime"));
                extensions.extend_from_slice(times);
            }
        }
        let mut fields: Vec<_> = extensions
            .iter()
            .map(|(key, value)| (key.as_str(), value.as_slice()))
            .collect();
        if !path.is_ascii() || path != header.path_bytes() {
            std::str::from_utf8(&path).map_err(std::io::Error::other)?;
            fields.push(("path", path.as_ref()));
            // Legacy readers still receive a valid ASCII header. PAX readers
            // take the complete original UTF-8 path, including long names.
            header.as_old_mut().name.fill(0);
            if let Some(ustar) = header.as_ustar_mut() {
                ustar.prefix.fill(0);
            }
            header.set_path(format!("PaxEntry-{index}"))?;
            header.set_cksum();
        }
        target.append_pax_extensions(fields)?;
        target.append(&header, &mut entry)?;
    }
    // Drain the producer after the first TAR end block. It can still be
    // writing padding, and its exit status remains authoritative.
    std::io::copy(&mut source.into_inner(), &mut std::io::sink())?;
    target.into_inner()?.flush()
}

// PAX can change the interpretation of subsequent data. Only handle ordinary
// files/directories, GNU long names, POSIX paths and timestamp records. Keep
// the original timestamp bytes (including fractional precision) per member.
#[derive(Default)]
pub(super) struct EditLayout {
    needs_pax: bool,
    timestamps: MemberTimes,
    retained: HashSet<String>,
}
impl EditLayout {
    pub(super) fn replacements(
        &self,
        names: &[String],
        cwd: Option<&Path>,
    ) -> Result<HashSet<String>, String> {
        let mut result = HashSet::new();
        if self.timestamps.is_empty() {
            return Ok(result);
        }
        let mut roots = std::collections::HashMap::new();
        for name in names {
            let path = Path::new(name);
            let (member, source) = if let Some(cwd) = cwd {
                (path, cwd.join(path))
            } else {
                (
                    Path::new(path.file_name().ok_or("missing input name")?),
                    path.to_owned(),
                )
            };
            roots.insert(member.to_owned(), source);
        }
        for name in self.timestamps.keys() {
            let member = validate_name(name)?;
            for prefix in member.ancestors() {
                let Some(source) = roots.get(prefix) else {
                    continue;
                };
                let suffix = member.strip_prefix(prefix).unwrap();
                let exists = if suffix.as_os_str().is_empty() {
                    source.exists()
                } else {
                    source.join(suffix).exists()
                };
                if exists {
                    result.insert(name.clone());
                    break;
                }
            }
        }
        Ok(result)
    }
}

pub(super) fn edit_layout_if_tar(
    path: &Path,
    ctl: &JobControl,
) -> Result<Option<EditLayout>, String> {
    let mut source = crate::engine_stream::pin(path)?;
    let len = source.metadata().map_err(|e| e.to_string())?.len();
    if len < 512 {
        return Ok(None);
    }
    let mut block = [0; 512];
    source.read_exact(&mut block).map_err(|e| e.to_string())?;
    let checksum = block[..148]
        .iter()
        .chain(&block[156..])
        .map(|&b| u32::from(b))
        .sum::<u32>()
        + 8 * 32;
    if block == [0; 512] {
        if len < 1024 || len % 512 != 0 {
            return Ok(None);
        }
        let mut padding = [0; 32 * 1024];
        loop {
            ctl.check()?;
            let n = source.read(&mut padding).map_err(|e| e.to_string())?;
            if n == 0 {
                break;
            }
            if padding[..n].iter().any(|&byte| byte != 0) {
                return Ok(None);
            }
        }
    } else if tar::Header::from_byte_slice(&block).cksum().ok() != Some(checksum) {
        return Ok(None);
    }
    check_edit_layout(path, ctl, None).map(Some)
}

fn check_edit_layout(
    path: &Path,
    ctl: &JobControl,
    tracked: Option<&MemberTimes>,
) -> Result<EditLayout, String> {
    let source = crate::engine_stream::pin(path)?;
    let mut archive = tar::Archive::new(std::io::BufReader::new(&*source));
    let mut layout = EditLayout::default();
    let mut extended = false;
    let mut next_path = None;
    let mut times = Vec::new();
    let mut metadata_bytes = 0usize;
    for result in archive
        .entries_with_seek()
        .map_err(|e| e.to_string())?
        .raw(true)
    {
        ctl.check()?;
        let mut entry = result.map_err(|e| format!("无法读取 TAR 编辑布局：{e}"))?;
        let kind = entry.header().entry_type();
        if kind.is_pax_local_extensions() || kind.is_gnu_longname() {
            if extended || entry.size() > 128 * 1024 {
                return Err("此 TAR 含不支持的扩展路径记录，无法无损编辑".into());
            }
            extended = true;
            if kind.is_pax_local_extensions() {
                let fields = entry
                    .pax_extensions()
                    .map_err(|e| e.to_string())?
                    .ok_or("无效的 TAR PAX 记录")?;
                for field in fields {
                    let field = field.map_err(|e| e.to_string())?;
                    match field.key_bytes() {
                        b"path" if next_path.is_none() => {
                            next_path = Some(field.value_bytes().to_vec())
                        }
                        b"mtime" | b"atime" | b"ctime" => {
                            times.push((
                                field.key().map_err(|e| e.to_string())?.to_owned(),
                                field.value_bytes().to_vec(),
                            ));
                        }
                        _ => return Err("此 TAR 含无法无损编辑的 PAX 扩展元数据".into()),
                    }
                }
            } else {
                let mut name = Vec::new();
                entry.read_to_end(&mut name).map_err(|e| e.to_string())?;
                if name.last() == Some(&0) {
                    name.pop();
                }
                layout.needs_pax |= !name.is_ascii();
                next_path = Some(name);
            }
        } else if kind.is_file() || (kind.is_dir() && entry.size() == 0) {
            if next_path.is_none() && !entry.header().path_bytes().is_ascii() {
                layout.needs_pax = true;
            }
            let raw = next_path
                .take()
                .map(std::borrow::Cow::Owned)
                .unwrap_or_else(|| entry.header().path_bytes());
            let name = std::str::from_utf8(&raw)
                .ok()
                .map(|s| s.trim_end_matches('/'));
            if let Some(name) = name.filter(|s| tracked.is_some_and(|m| m.contains_key(*s))) {
                layout.retained.insert(name.to_owned());
            }
            if !times.is_empty() {
                let name = name.ok_or("无法核对非 UTF-8 TAR 时间记录")?.to_owned();
                times.sort();
                metadata_bytes = metadata_bytes.saturating_add(
                    name.len()
                        + 256
                        + times
                            .iter()
                            .map(|(k, v)| k.len() + v.len() + 64)
                            .sum::<usize>(),
                );
                if metadata_bytes > 128 * 1024 * 1024 {
                    return Err("TAR 编辑时间戳目录超过 128 MiB".into());
                }
                if layout
                    .timestamps
                    .insert(name, std::mem::take(&mut times))
                    .is_some()
                {
                    return Err("无法无损编辑带有重复成员时间记录的 TAR".into());
                }
            }
            next_path = None;
            extended = false;
        } else {
            return Err("此 TAR 含普通文件和目录以外的记录，无法保证无损编辑".into());
        }
    }
    if extended {
        return Err("TAR 末尾的路径记录没有对应成员".into());
    }
    Ok(layout)
}

pub(super) fn finish_edit(
    path: &Path,
    original: &EditLayout,
    action: &str,
    inputs: &[String],
    replacements: &HashSet<String>,
    opts: &EngineOptions,
    ctl: &JobControl,
) -> Result<(), String> {
    let track_removed =
        (action == "add" && opts.update_mode == UpdateMode::Sync).then_some(&original.timestamps);
    let edited = check_edit_layout(path, ctl, track_removed)?;
    let selected = Selection::new(inputs);
    let renames: std::collections::HashMap<_, _> = if action == "rename" {
        inputs
            .chunks_exact(2)
            .map(|pair| (pair[0].replace('\\', "/"), pair[1].replace('\\', "/")))
            .collect()
    } else {
        Default::default()
    };
    let mut restore = MemberTimes::new();
    for (name, times) in &original.timestamps {
        if (action == "delete" && selected.contains(name))
            || replacements.contains(name)
            || (track_removed.is_some() && !edited.retained.contains(name))
        {
            continue;
        }
        let mut expected = std::borrow::Cow::Borrowed(name.as_str());
        let mut prefix = name.as_str();
        loop {
            if let Some(new) = renames.get(prefix) {
                expected = std::borrow::Cow::Owned(format!("{new}{}", &name[prefix.len()..]));
                break;
            }
            let Some((parent, _)) = prefix.rsplit_once('/') else {
                break;
            };
            prefix = parent;
        }
        if edited.timestamps.get(expected.as_ref()) != Some(times) {
            if action == "rename"
                && expected != name.as_str()
                && opts.codepage.is_none_or(|cp| cp == 65001)
            {
                restore.insert(expected.into_owned(), times.clone());
            } else {
                return Err(format!("编辑会丢失 {name} 的 PAX 时间记录，已保留原 TAR"));
            }
        }
    }
    if (!edited.needs_pax && restore.is_empty()) || opts.codepage.is_some_and(|cp| cp != 65001) {
        return Ok(());
    }
    // The caller owns this private staging directory. Only replace its
    // candidate, after all encoding and writes complete. The source revision,
    // verification, cancellation and atomic commit remain with the edit job.
    let source = File::open(path).map_err(|e| e.to_string())?;
    let metadata = source.metadata().map_err(|e| e.to_string())?;
    let staged =
        tempfile::NamedTempFile::new_in(path.parent().ok_or("missing TAR staging directory")?)
            .map_err(|e| e.to_string())?;
    write_portable_headers(
        source,
        staged.reopen().map_err(|e| e.to_string())?,
        ctl,
        &restore,
    )
    .map_err(|e| e.to_string())?;
    let modified = metadata.modified().map_err(|e| e.to_string())?;
    staged
        .as_file()
        .set_times(fs::FileTimes::new().set_modified(modified))
        .map_err(|e| e.to_string())?;
    let staged = staged.into_temp_path();
    if !restore.is_empty() {
        let final_layout = check_edit_layout(&staged, ctl, None)?;
        if restore
            .iter()
            .any(|(name, times)| final_layout.timestamps.get(name) != Some(times))
        {
            return Err("无法验证重命名成员的 PAX 时间记录，已保留原 TAR".into());
        }
    }
    ctl.check()?;
    staged.persist(path).map_err(|e| e.error.to_string())?;
    Ok(())
}

pub(super) fn encode_tar_output(
    paths: &[PathBuf],
    opts: &EngineOptions,
    output: File,
    parent: &Path,
) -> Result<(), String> {
    let mut args = base("a", opts)?;
    compression(&mut args, "tar", opts)?;
    #[cfg(windows)]
    if !opts.input_aliases.is_empty() {
        if opts.codepage.is_some_and(|cp| cp != 65001) {
            return Err("自定义 TAR 包内名称仅支持 UTF-8。".into());
        }
        return input_aliases::encode_tar(paths, opts, output, parent);
    }
    // Respect an explicitly requested legacy filename encoding.
    let utf8 = opts.codepage.is_none_or(|page| page == 65001);
    if utf8 {
        args.extend(["-mm=gnu".into(), "-mcp=65001".into()]);
    }
    args.extend(["-so".into(), "-an".into(), "--".into()]);
    args.extend(paths.iter().map(|path| path.display().to_string()));
    if !utf8 {
        return run(&args, None, opts, Some(output)).map(|_| ());
    }
    let (reader, writer) = directory_capture::pipe().map_err(|error| error.to_string())?;
    thread::scope(|scope| {
        let producer = scope.spawn(move || run(&args, None, opts, Some(writer)));
        let result = write_portable_headers(reader, output, &control(opts), &MemberTimes::new());
        producer
            .join()
            .map_err(|_| "TAR encoder stopped unexpectedly".to_owned())??;
        result.map_err(|error| error.to_string())
    })
}
