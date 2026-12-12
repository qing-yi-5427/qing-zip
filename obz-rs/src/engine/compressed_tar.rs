//! Read ordinary compressed TAR directly from the verified decoder pipe.
use super::*;

pub(super) fn codec(path: &str) -> Option<&'static str> {
    let lower = path.to_ascii_lowercase();
    if lower.ends_with(".tar.gz") || lower.ends_with(".tgz") {
        Some("gzip")
    } else if [".tar.bz2", ".tbz", ".tbz2"].iter().any(|s| lower.ends_with(s)) {
        Some("bzip2")
    } else if lower.ends_with(".tar.xz") || lower.ends_with(".txz") {
        Some("xz")
    } else if [".tar.zst", ".tar.zstd", ".tzst"].iter().any(|s| lower.ends_with(s)) {
        Some("zstd")
    } else if lower.ends_with(".tar.lzma") || lower.ends_with(".tlz") {
        Some("lzma")
    } else {
        None
    }
}

pub(super) fn has_ustar_header(mut file: &File) -> Result<bool, String> {
    if file.metadata().map_err(|error| error.to_string())?.len() < 512 {
        return Ok(false);
    }
    let mut block = [0u8; 512];
    file.rewind().and_then(|_| file.read_exact(&mut block)).map_err(|error| error.to_string())?;
    file.rewind().map_err(|error| error.to_string())?;
    let checksum = block[..148].iter().chain(&block[156..]).map(|byte| u32::from(*byte)).sum::<u32>() + 8 * 32;
    Ok(matches!(&block[257..263], b"ustar\0" | b"ustar ")
        && tar::Header::from_byte_slice(&block).cksum().is_ok_and(|value| value == checksum))
}

// Size fields are advisory only. Gzip stores its final member size modulo 2^32,
// and concatenated streams can have more data than any individual frame.
fn inner_size_hint(mut file: &File, codec: &str) -> Option<u64> {
    file.rewind().ok()?;
    let mut head = [0; 18];
    file.read_exact(&mut head).ok()?;
    match codec {
        "gzip" if head.starts_with(&[0x1f, 0x8b, 8]) => {
            file.seek(SeekFrom::End(-4)).ok()?;
            let mut tail = [0; 4];
            file.read_exact(&mut tail).ok()?;
            Some(u64::from(u32::from_le_bytes(tail)))
        }
        "zstd" if head.starts_with(&[0x28, 0xb5, 0x2f, 0xfd]) => {
            let descriptor = head[4];
            let single = descriptor & 0x20 != 0;
            let start = 5 + usize::from(!single) + [0, 1, 2, 4][(descriptor & 3) as usize];
            let width = [usize::from(single), 2, 4, 8][(descriptor >> 6) as usize];
            if width == 0 { return None; }
            let mut bytes = [0; 8];
            bytes[..width].copy_from_slice(head.get(start..start + width)?);
            Some(u64::from_le_bytes(bytes) + if width == 2 { 256 } else { 0 })
        }
        "lzma" => Some(u64::from_le_bytes(head[5..13].try_into().ok()?)).filter(|n| *n != u64::MAX),
        _ => None,
    }
}

pub(super) fn fallback_notice(file: &File, codec: &str, root: &Path) -> String {
    let parent = root.parent().unwrap_or(root);
    #[cfg(windows)]
    let available = available_stage_space(parent);
    #[cfg(not(windows))]
    let available = None;
    let format = |n: u64| format!("{} MiB", n.div_ceil(1024 * 1024));
    let need = inner_size_hint(file, codec).filter(|&size| size != 0)
        .map(|n| format!("预计至少 {}", format(n))).unwrap_or_else(|| "所需空间未知".into());
    let free = available.map(|n| format!("{} MiB", n / (1024 * 1024))).unwrap_or_else(|| "未知".into());
    format!("需暂存完整 TAR · {} · {need} · 可用空间 {free}", parent.display())
}

pub(super) enum Request<'a> {
    List,
    Test,
    Preview(&'a Path, u64),
    Batch(&'a mut Batch),
    Selected(&'a Selection<'a>, &'a Path, &'a mut CheckedDirectories),
}
pub(super) struct Listing {
    pub(super) entries: Vec<Entry>,
    pub(super) bytes: Option<Vec<u8>>,
}

/// Keep only selected files in the same protected stage used by the ordinary
/// publisher. Drop descendant handles before removing the stage, including on
/// fallback when a late PAX record requires the compatibility decoder.
pub(super) struct Projection {
    pub entries: Vec<Entry>,
    pub guards: CheckedDirectories,
    pub stage: StagingDir,
    pub parents: CheckedDirectories,
}

pub(super) fn project(path: &str, opts: &EngineOptions) -> Result<Option<Projection>, String> {
    if opts.codepage.is_some() || crate::machine_policy::scope().restricted() {
        return Ok(None);
    }
    let selection = Selection::new(&opts.selected);
    let mut parents = CheckedDirectories::default();
    let stage = new_fallback_stage(&std::env::temp_dir(), &mut parents)?;
    let mut guards = stage.guards(None)?;
    guards.check(stage.path())?;
    let request = Request::Selected(&selection, stage.path(), &mut guards);
    let Some(listing) = scan(path, opts, request)? else { return Ok(None); };
    Ok(Some(Projection { entries: listing.entries, guards, stage, parents }))
}

// Up to eight desktop thumbnails share one scan. Spill only requested,
// individually bounded data beyond 16 MiB into a delete-on-close file.
const PREVIEW_BYTES: u64 = 32 * 1024 * 1024;
pub(super) struct Batch {
    offsets: HashMap<PathBuf, Option<(u64, u64)>>,
    data: tempfile::SpooledTempFile,
}
impl Batch {
    fn collect(&mut self, path: &Path, size: u64, source: &mut impl Read) -> Result<(), String> {
        let Some(slot) = self.offsets.get_mut(path) else { return Ok(()) };
        if slot.is_some() { return Err("duplicate TAR preview member".into()); }
        let start = self.data.stream_position().map_err(|e| e.to_string())?;
        let amount = size.min(PREVIEW_BYTES);
        let read = std::io::copy(&mut source.take(amount), &mut self.data).map_err(|e| e.to_string())?;
        if read != amount { return Err("TAR preview size mismatch".into()); }
        *slot = Some((start, size));
        Ok(())
    }
    fn read(&mut self, name: &str, limit: u64, prefix: bool) -> Result<(Vec<u8>, bool), String> {
        if limit == 0 || limit > PREVIEW_BYTES { return Err("invalid archive preview limit".into()); }
        let (start, size) = self.offsets.get(&validate_name(name)?).copied().flatten()
            .ok_or("preview entry not found")?;
        if size > limit && !prefix { return Err(format!("preview exceeds {limit} byte limit")); }
        let mut bytes = vec![0; size.min(limit) as usize];
        self.data.seek(SeekFrom::Start(start)).and_then(|_| self.data.read_exact(&mut bytes))
            .map_err(|e| e.to_string())?;
        Ok((bytes, size > limit))
    }
}

pub(super) fn with_preview_batch<T>(
    path: &str, names: &[&str], opts: &EngineOptions,
    read: impl FnOnce(&mut dyn FnMut(&str, u64, bool) -> Result<(Vec<u8>, bool), String>) -> Result<T, String>,
) -> Result<Option<T>, String> {
    if names.is_empty() || names.len() > 8 { return Ok(None); }
    let policy = crate::machine_policy::scope();
    let _source = crate::engine_stream::pin(&absolute(path)?)?;
    let mut batch = Batch {
        offsets: names.iter().filter_map(|name| validate_name(name).ok().map(|path| (path, None))).collect(),
        data: tempfile::spooled_tempfile(16 * 1024 * 1024),
    };
    if scan(path, opts, Request::Batch(&mut batch))?.is_none() {
        // A late extension can change payload interpretation. Discard every
        // tentative byte, then share a single verified, seekable inner TAR.
        drop(batch);
        let (_temp, inner) = unpack_tar(path, opts)?;
        return super::with_preview_batch(&inner, names, opts, read);
    }
    let ctl = control(opts);
    ctl.check()?;
    policy.validate_output()?;
    let result = read(&mut |name, limit, prefix| {
        ctl.check()?;
        batch.read(name, limit, prefix)
    })?;
    ctl.check()?;
    policy.validate_output()?;
    Ok(Some(result))
}

pub(super) fn scan(path: &str, opts: &EngineOptions, request: Request<'_>) -> Result<Option<Listing>, String> {
    let policy = crate::machine_policy::scope();
    if policy.restricted() || opts.codepage.is_some() {
        return Ok(None);
    }
    let format = codec(path).ok_or("unsupported compressed TAR container")?;
    let input = absolute(path)?;
    let _source = crate::engine_stream::pin(&input)?;
    let ctl = control(opts);
    ctl.set("decompressing", None, "Reading compressed TAR stream");
    let mut args = base("x", opts)?;
    args.extend([format!("-t{format}"), "-so".into(), "--".into(), input.display().to_string()]);
    let (reader, writer) = match directory_capture::pipe() {
        Ok(pipe) => pipe,
        Err(error) if error.kind() == std::io::ErrorKind::Unsupported => return Ok(None),
        Err(error) => return Err(error.to_string()),
    };
    let result = thread::scope(|scope| -> Result<Option<Listing>, String> {
        let decoder = scope.spawn(move || run(&args, None, opts, Some(writer)));
        let parsed = scan_stream(std::io::BufReader::with_capacity(128 * 1024, reader), &ctl, request);
        let status = decoder.join().map_err(|_| "compressed TAR decoder stopped unexpectedly".to_owned())?;
        ctl.check()?;
        let Some(parsed) = parsed? else {
            // The reader closed the pipe after an extended TAR header. The
            // compatibility path performs its own fully checked decode.
            return Ok(None);
        };
        status?;
        Ok(Some(parsed))
    })?;
    policy.unchanged()?;
    Ok(result)
}

#[cfg(test)]
thread_local! {
    static BEFORE_TAR_ENCODER: std::cell::RefCell<Option<Box<dyn FnOnce()>>> = const { std::cell::RefCell::new(None) };
}

pub(super) fn create_stream(
    output: &Path, inputs: &[String], codec: &str, opts: &EngineOptions,
) -> Result<Option<Vec<String>>, String> {
    let policy = crate::machine_policy::scope();
    // Timestamp preservation requires the regular writer's seekable wrapper
    // metadata and source snapshot semantics.
    if policy.restricted() || output.to_str().and_then(self::codec) != Some(codec)
        || opts.store_atime.is_some() || opts.store_ctime.is_some()
        || opts.store_mtime.is_some() || opts.archive_timestamp != ArchiveTimestamp::Default
    {
        return Ok(None);
    }
    let (reader, writer) = match directory_capture::pipe() {
        Ok(pipe) => pipe,
        Err(error) if error.kind() == std::io::ErrorKind::Unsupported => return Ok(None),
        Err(error) => return Err(error.to_string()),
    };
    let paths = if opts.input_aliases.is_empty() { input_paths(inputs)? }
        else { projected_roots(inputs, &opts.input_aliases)? };
    let ctl = control(opts);
    ctl.check()?;
    no_links(output)?;
    if output.exists() {
        return Err("output archive already exists; use update to modify it".into());
    }
    let parent = output.parent().ok_or("output has no parent")?;
    reject_output_in_inputs(parent, &paths)?;
    fs::create_dir_all(parent).map_err(|error| error.to_string())?;
    reject_output_in_inputs(parent, &paths)?;
    let stage = tempfile::tempdir_in(parent).map_err(|error| error.to_string())?;
    let candidate = stage.path().join(output.file_name().ok_or("output has no filename")?);

    let mut compressor = base("a", opts)?;
    compression(&mut compressor, codec, opts)?;
    compressor.extend(["-sicontents.tar".into(), "--".into(), candidate.display().to_string()]);
    ctl.set("compressing", None, "Creating compressed TAR stream");
    #[cfg(test)]
    BEFORE_TAR_ENCODER.with(|hook| {
        if let Some(hook) = hook.borrow_mut().take() { hook(); }
    });
    thread::scope(|scope| -> Result<(), String> {
        let encoder = scope.spawn(move || tar_paths::encode_tar_output(&paths, opts, writer, parent));
        let compressed = run_program_log_with_directory(
            executable()?, &compressor, None, opts, None, false, false, None, Some(reader), EngineLifetime::Ordinary,
        ).and_then(|(log, _)| read_engine_output(log));
        let encoded = encoder.join().map_err(|_| "TAR encoder stopped unexpectedly".to_owned())?;
        ctl.check()?;
        compressed?;
        encoded?;
        Ok(())
    })?;
    ctl.check()?;
    policy.validate_output()?;
    let outputs = compression_outputs::publish(&[(candidate, output.to_owned())], &ctl, false)?;
    ctl.set("complete", Some(100), "Archive created");
    Ok(Some(outputs))
}

struct Counted<'a, R> {
    inner: R,
    bytes: u64,
    ctl: &'a JobControl,
}
impl<R: Read> Read for Counted<'_, R> {
    fn read(&mut self, buf: &mut [u8]) -> std::io::Result<usize> {
        self.ctl.check().map_err(std::io::Error::other)?;
        let count = self.inner.read(buf)?;
        self.bytes = self.bytes.checked_add(count as u64).ok_or(std::io::ErrorKind::InvalidData)?;
        Ok(count)
    }
}

#[derive(Default)]
struct LocalPax {
    path: Option<Vec<u8>>,
    modified: Option<String>,
    accessed: Option<String>,
    changed: Option<String>,
}

// Parse a bounded POSIX decimal timestamp without rounding fractional seconds
// via floating point. Unsupported precision stays with the compatible reader.
fn pax_time(value: &[u8]) -> Option<String> {
    let text = std::str::from_utf8(value).ok()?;
    let (whole, fraction) = match text.split_once('.') {
        Some((_, "")) => return None,
        Some(pair) => pair,
        None => (text, ""),
    };
    if fraction.len() > 9 || !fraction.bytes().all(|c| c.is_ascii_digit()) { return None; }
    let mut seconds = whole.parse::<i64>().ok()?;
    let mut nanos = fraction.bytes().fold(0u32, |v, c| v * 10 + u32::from(c - b'0'))
        * 10u32.pow(9 - fraction.len() as u32);
    if whole.starts_with('-') && nanos != 0 {
        seconds = seconds.checked_sub(1)?;
        nanos = 1_000_000_000 - nanos;
    }
    Some(chrono::DateTime::from_timestamp(seconds, nanos)?
        .format("%Y-%m-%d %H:%M:%S%.fZ").to_string())
}

fn parse_local_pax(data: &[u8]) -> Option<LocalPax> {
    // PaxExtensions ends on a blank line. Never silently ignore trailing
    // extension records, such as a size override or sparse-file map.
    if !data.ends_with(b"\n") || data.starts_with(b"\n") || data.windows(2).any(|s| s == b"\n\n") {
        return None;
    }
    let mut pax = LocalPax::default();
    for field in tar::PaxExtensions::new(data) {
        let field = field.ok()?;
        let value = field.value_bytes();
        match field.key_bytes() {
            b"path" if pax.path.is_none() => pax.path = Some(value.to_vec()),
            b"mtime" if pax.modified.is_none() => pax.modified = Some(pax_time(value)?),
            b"atime" if pax.accessed.is_none() => pax.accessed = Some(pax_time(value)?),
            // POSIX ctime describes a metadata change, not creation.
            b"ctime" if pax.changed.is_none() => pax.changed = Some(pax_time(value)?),
            _ => return None,
        }
    }
    Some(pax)
}

fn scan_stream(reader: impl Read, ctl: &JobControl, mut request: Request<'_>) -> Result<Option<Listing>, String> {
    let mut archive = tar::Archive::new(Counted { inner: reader, bytes: 0, ctl });
    let mut payload_end = 0u64;
    let mut entries = Vec::new();
    let mut bytes = None;
    let mut metadata_bytes = 0usize;
    let mut seen = HashSet::new();
    let mut pending = None;
    for item in archive.entries().map_err(|error| error.to_string())?.raw(true) {
        ctl.check()?;
        let mut item = item.map_err(|error| format!("invalid TAR: {error}"))?;
        let header = item.header();
        let kind = header.entry_type();
        if kind.is_pax_local_extensions() {
            if pending.is_some() || item.size() > 128 * 1024 { return Ok(None); }
            let mut data = vec![0; item.size() as usize];
            item.read_exact(&mut data).map_err(|e| e.to_string())?;
            pending = parse_local_pax(&data);
            if pending.is_none() { return Ok(None); }
            continue;
        }
        let pax = pending.take().unwrap_or_default();
        let path = pax.path.map(std::borrow::Cow::Owned).unwrap_or_else(|| item.path_bytes());
        let Ok(name) = std::str::from_utf8(&path) else { return Ok(None) };
        let size = item.size();
        if !(kind.is_file() || (kind.is_dir() && size == 0))
            || name.is_empty() || (kind.is_file() && name.ends_with('/'))
        {
            return Ok(None);
        }
        if name.contains(['\\', '\r', '\n', '\0']) {
            return Ok(None);
        }
        let padded = (size.checked_add(511).ok_or("invalid TAR member size")? / 512) * 512;
        payload_end = item.raw_file_position().checked_add(padded).ok_or("invalid TAR member position")?;
        let name = name.trim_end_matches('/');
        if kind.is_dir() && name == "." { continue; }
        let relative = validate_name(name)?;
        let name = if cfg!(windows) { name.replace('/', "\\") } else { name.to_owned() };
        validate_listing_member(&name, kind.is_dir(), "", &mut seen)?;
        // Include the inventory's allocations and the later tree-validation
        // keys when deciding how much metadata can be retained.
        metadata_bytes = metadata_bytes.saturating_add(384 + name.len().saturating_mul(4));
        if metadata_bytes > 128 * 1024 * 1024 {
            return Err("压缩 TAR 目录超过 128 MiB 元数据预算，请拆成较小的归档".into());
        }
        let modified = pax.modified.or_else(|| header.mtime().ok().and_then(|mtime| i64::try_from(mtime).ok())
            .and_then(|mtime| chrono::DateTime::from_timestamp(mtime, 0))
            .map(|mtime| mtime.format("%Y-%m-%d %H:%M:%SZ").to_string())).unwrap_or_default();
        let entry = Entry {
            name,
            size,
            size_known: true,
            is_dir: kind.is_dir(),
            packed_size: 0,
            encrypted: false,
            created: String::new(),
            accessed: pax.accessed.unwrap_or_default(),
            modified,
            crc: String::new(),
            method: String::new(),
            comment: String::new(),
            attributes: String::new(),
        };
        match &mut request {
            Request::Preview(path, limit) if kind.is_file() && relative == *path => {
                if size > *limit {
                    return Err(format!("preview exceeds {limit} byte limit"));
                }
                let mut content = Vec::with_capacity(size as usize);
                (&mut item).take(*limit + 1).read_to_end(&mut content).map_err(|error| error.to_string())?;
                if content.len() as u64 != size {
                    return Err("TAR preview size mismatch".into());
                }
                bytes = Some(content);
            }
            Request::Batch(batch) if kind.is_file() => batch.collect(&relative, size, &mut item)?,
            Request::Selected(selection, root, guards) if selection.contains_entry(&entry) => {
                let target = root.join(&relative);
                if entry.is_dir {
                    guards.create_dirs(&target)?;
                } else {
                    let mut output = create_staged_output(&target, guards)?;
                    let count = std::io::copy(&mut item, &mut output).map_err(|e| e.to_string())?;
                    if count != size { return Err("TAR selected member size mismatch".into()); }
                }
            }
            _ => {}
        }
        entries.push(entry);
    }
    if pending.is_some() { return Ok(None); }
    // Finish the compressed stream and require zero padding after TAR's end.
    // The decoder's exit code then checks the outer trailer and CRC.
    let mut raw = archive.into_inner();
    if raw.bytes != payload_end.checked_add(512).ok_or("invalid TAR member position")? {
        return Err("missing TAR end record".into());
    }
    let mut tail = [0; 32 * 1024];
    loop {
        ctl.check()?;
        let n = raw.read(&mut tail).map_err(|error| error.to_string())?;
        if n == 0 { break; }
        if tail[..n].iter().any(|&byte| byte != 0) {
            return Err("nonzero data after the TAR end record".into());
        }
    }
    if raw.bytes < payload_end.checked_add(1024).ok_or("invalid TAR length")? || raw.bytes % 512 != 0 {
        return Err("incomplete TAR end records".into());
    }
    expected_tree(&entries)?;
    Ok(Some(Listing { entries, bytes }))
}

#[cfg(all(test, windows))]
mod tests {
    use super::*;

    fn ordinary_tar() -> Vec<u8> {
        let mut builder = tar::Builder::new(Vec::new());
        for (name, mode, kind, body) in [
            ("docs", 0o711, tar::EntryType::Directory, b"".as_slice()),
            ("docs/note.txt", 0o444, tar::EntryType::Regular, b"hello".as_slice()),
            ("ignored.bin", 0o644, tar::EntryType::Regular, b"elsewhere".as_slice()),
        ] {
            let mut header = tar::Header::new_ustar();
            header.set_mode(mode);
            header.set_size(body.len() as u64);
            header.set_mtime(1_700_000_000);
            header.set_entry_type(kind);
            builder.append_data(&mut header, name, body).unwrap();
        }
        builder.into_inner().unwrap()
    }

    fn pax_fixture(extra: Option<(&str, &[u8])>) -> Vec<u8> {
        let mut builder = tar::Builder::new(Vec::new());
        for (index, (name, data, kind)) in [
            ("./", &b""[..], tar::EntryType::Directory),
            ("./docs/first.txt", &b"hello"[..], tar::EntryType::Regular),
            ("./ignore.bin", &vec![0x4a; 1024 * 1024][..], tar::EntryType::Regular),
            ("./docs/empty/", &b""[..], tar::EntryType::Directory),
        ].into_iter().enumerate() {
            let mut fields = vec![
                ("path", name.as_bytes()), ("mtime", b"1701000000.125"),
                ("atime", b"1701000000.5"), ("ctime", b"1701000000"),
            ];
            if index == 2 { fields.extend(extra); }
            builder.append_pax_extensions(fields).unwrap();
            let mut header = tar::Header::new_ustar();
            header.set_size(data.len() as u64);
            header.set_mode(0o644);
            header.set_mtime(1_000);
            header.set_entry_type(kind);
            builder.append_data(&mut header, format!("placeholder-{index}"), data).unwrap();
        }
        builder.into_inner().unwrap()
    }

    #[test]
    fn selected_tar_retains_only_requested_files_and_checks_tail_before_publication() {
        let dir = tempfile::tempdir().unwrap();
        let source = dir.path().join("docs.tar");
        fs::write(&source, pax_fixture(None)).unwrap();
        let opts = EngineOptions { selected: vec!["docs/".into()], ..Default::default() };
        for codec in ["gzip", "zstd"] {
            let raw = dir.path().join(if codec == "gzip" { "frame.gz" } else { "frame.zst" });
            create(raw.to_str().unwrap(), &[source.display().to_string()], codec, &Default::default()).unwrap();
            let archive = dir.path().join(if codec == "gzip" { "docs.tar.gz" } else { "docs.tar.zst" });
            fs::rename(raw, &archive).unwrap();
            let path = archive.to_str().unwrap();
            {
                let captured = project(path, &opts).unwrap().expect("PAX timestamp scan");
                let staged = captured.stage.path();
                assert_eq!(captured.entries.len(), 3);
                assert_eq!(captured.entries[0].modified, "2023-11-26 12:00:00.125Z");
                assert_eq!(fs::read(staged.join("docs/first.txt")).unwrap(), b"hello");
                assert!(staged.join("docs/empty").is_dir());
                assert!(!staged.join("ignore.bin").exists());
            }
            let output = dir.path().join(codec);
            let (count, layout) = extract_smart_engine(path, output.to_str().unwrap(), &opts, false).unwrap();
            assert_eq!(count, 1);
            assert_eq!(Path::new(&layout.directory), output);
            let first = output.join("docs/first.txt");
            assert_eq!(fs::read(&first).unwrap(), b"hello");
            assert_eq!(fs::metadata(&first).unwrap().modified().unwrap(),
                std::time::UNIX_EPOCH + Duration::from_millis(1_701_000_000_125));
            assert!(output.join("docs/empty").is_dir());
            assert!(!output.join("ignore.bin").exists());
            let bad = dir.path().join(format!("bad-{codec}"));
            let mut corrupt = fs::read(&archive).unwrap();
            corrupt.truncate(corrupt.len() - 3);
            fs::write(archive.as_path(), corrupt).unwrap();
            assert!(extract(path, bad.to_str().unwrap(), &opts).is_err());
            assert!(!bad.exists());
        }
    }

    #[test]
    fn batch_reads_share_a_validated_tar_scan_and_reject_incomplete_streams() {
        let dir = tempfile::tempdir().unwrap();
        let source = dir.path().join("test.tar");
        let archive = dir.path().join("test.tgz");
        let path = archive.to_str().unwrap();
        fs::write(&source, pax_fixture(None)).unwrap();
        let opts = EngineOptions::default();
        create(path, &[source.display().to_string()], "gzip", &opts).unwrap();
        let names = ["docs/first.txt", "ignore.bin", "missing.txt"];
        super::super::with_preview_batch(path, &names, &opts, |read| {
            assert_eq!(read(names[0], 5, false)?.0, b"hello");
            assert!(read(names[0], 4, false).is_err());
            assert_eq!(read(names[1], 10, true)?, (vec![0x4a; 10], true));
            assert!(read(names[2], 32, false).is_err());
            Ok(())
        }).unwrap().expect("compressed TAR batch");
        let mut bytes = fs::read(&archive).unwrap();
        bytes.truncate(bytes.len() - 4);
        fs::write(&archive, bytes).unwrap();
        assert!(super::super::with_preview_batch::<()>(path, &names, &opts, |_| panic!("invalid data published")).is_err());
    }

    #[test]
    fn unknown_pax_fields_keep_compatibility_and_cancel_stops_reads() {
        let ctl = JobControl::new();
        for field in [("mtime", b"1".as_slice()), ("size", b"9"), ("custom", b"test")] {
            assert!(scan_stream(&pax_fixture(Some(field))[..], &ctl, Request::List).unwrap().is_none());
        }
        assert_eq!(pax_time(b"-0.125").unwrap(), "1969-12-31 23:59:59.875Z");
        assert!(pax_time(b"0.1234567891").is_none());
        ctl.cancel();
        assert!(scan_stream(&ordinary_tar()[..], &ctl, Request::List).is_err());
    }

    #[test]
    fn late_pax_fallback_rechecks_the_archive_and_reports_shared_sizes() {
        let dir = tempfile::tempdir().unwrap();
        let source = dir.path().join("test.tar");
        let archive = dir.path().join("test.tar.gz");
        let path = archive.to_str().unwrap();
        let data = pax_fixture(Some(("comment", b"preserve me")));
        fs::write(&source, &data).unwrap();
        create(path, &[source.display().to_string()], "gzip", &Default::default()).unwrap();
        let opts = EngineOptions { selected: vec!["docs/first.txt".into()], ..Default::default() };
        let file = File::open(&archive).unwrap();
        assert_eq!(inner_size_hint(&file, "gzip"), Some(data.len() as u64));
        let message = fallback_notice(&file, "gzip", dir.path());
        assert!(message.contains("预计至少") && message.contains("可用空间"));
        assert!(project(path, &opts).unwrap().is_none());
        let entries = list(path, &opts).unwrap();
        assert!(entries.iter().all(|e| e.packed_size == 0 && (e.is_dir || e.method == "TAR + gzip")));
        super::super::with_preview_batch(path, &["docs/first.txt", "ignore.bin"], &opts, |read| {
            assert_eq!(read("docs/first.txt", 5, false)?.0, b"hello");
            assert!(read("ignore.bin", 128, false).is_err());
            Ok(())
        }).unwrap().expect("one compatibility decode for the entire batch");
        let destination = dir.path().join("out");
        assert_eq!(extract(path, destination.to_str().unwrap(), &opts).unwrap(), 1);
        assert_eq!(fs::read(destination.join("docs/first.txt")).unwrap(), b"hello");
        assert!(!destination.join("ignore.bin").exists());
    }

    #[test]
    fn portable_tar_preserves_unicode_paths_and_can_stream_its_own_pax_records() {
        let root = tempfile::tempdir().unwrap();
        let folder = root.path().join("中文");
        let name = format!("{}.txt", "长文件名".repeat(12));
        fs::create_dir_all(folder.join("空目录")).unwrap();
        fs::write(folder.join(&name), b"hello").unwrap();
        let archive = root.path().join("portable.tar");
        let opts = EngineOptions::default();
        create(archive.to_str().unwrap(), &[folder.display().to_string()], "tar", &opts).unwrap();

        let mut source = tar::Archive::new(File::open(&archive).unwrap());
        let mut paths = Vec::new();
        for item in source.entries().unwrap() {
            let mut item = item.unwrap();
            let path = item.path_bytes().into_owned();
            let fields = item.pax_extensions().unwrap().expect("explicit UTF-8 PAX header");
            let value = fields.map(Result::unwrap).find(|field| field.key_bytes() == b"path")
                .unwrap().value_bytes().to_owned();
            assert_eq!(value, path);
            paths.push(String::from_utf8(path).unwrap().trim_end_matches('/').to_owned());
        }
        for expected in ["中文".to_owned(), "中文/空目录".to_owned(), format!("中文/{name}")] {
            assert!(paths.contains(&expected), "{expected}");
        }
        let preview = validate_name(&format!("中文/{name}")).unwrap();
        let read = scan_stream(File::open(archive).unwrap(), &JobControl::new(), Request::Preview(&preview, 5))
            .unwrap().expect("path-only PAX records should stream");
        assert_eq!(read.bytes.unwrap(), b"hello");
    }

    #[test]
    fn ordinary_tar_edits_keep_unicode_names_and_posix_timestamp_precision() {
        let root = tempfile::tempdir().unwrap();
        let archive = root.path().join("source.tar");
        let mut tar = tar::Builder::new(File::create(&archive).unwrap());
        tar.append_pax_extensions([("mtime", b"1701000000.375".as_slice())]).unwrap();
        let mut header = tar::Header::new_ustar();
        header.set_mode(0o644);
        header.set_size(3);
        header.set_mtime(1_701_000_000);
        tar.append_data(&mut header, "old.txt", b"old".as_slice()).unwrap();
        drop(tar.into_inner().unwrap());
        let new_file = root.path().join("新增.txt");
        fs::write(&new_file, b"new").unwrap();
        let path = archive.to_str().unwrap();
        let opts = EngineOptions::default();
        update(path, "add", &[new_file.display().to_string()], &opts).unwrap();
        update(path, "rename", &["old.txt".into(), "报告.txt".into()], &opts).unwrap();
        let mut read = tar::Archive::new(File::open(&archive).unwrap());
        let mut names = Vec::new();
        for source in read.entries().unwrap() {
            let mut entry = source.unwrap();
            let name = String::from_utf8(entry.path_bytes().into_owned()).unwrap();
            let fields: std::collections::HashMap<_, _> = entry.pax_extensions().unwrap().unwrap()
                .map(|field| { let field = field.unwrap(); (field.key().unwrap().to_owned(), field.value_bytes().to_vec()) }).collect();
            assert_eq!(fields["path"], name.as_bytes());
            if name == "报告.txt" { assert_eq!(fields["mtime"], b"1701000000.375"); }
            names.push(name);
        }
        names.sort();
        assert_eq!(names, ["报告.txt", "新增.txt"]);
        drop(read);
        let replace = root.path().join("报告.txt");
        fs::write(&replace, b"replacement").unwrap();
        update(path, "add", &[replace.display().to_string()], &opts).unwrap();
        assert_eq!(preview(path, "报告.txt", &opts).unwrap(), b"replacement");
    }

    #[test]
    fn compressed_tar_stream_matches_reference_for_gzip_bzip2_xz() {
        let temporary = tempfile::tempdir().unwrap();
        let source = temporary.path().join("data.tar");
        fs::write(&source, ordinary_tar()).unwrap();
        let opts = EngineOptions::default();
        let tar_path = source.to_str().unwrap();
        let mut reference = list_raw(tar_path, &opts).unwrap();
        for entry in &mut reference { entry.packed_size = 0; }
        let target = validate_name("docs/note.txt").unwrap();
        for (codec, extension) in [("gzip", "gz"), ("bzip2", "bz2"), ("xz", "xz")] {
            let archive = temporary.path().join(format!("data.tar.{extension}"));
            let path = archive.to_str().unwrap();
            create(path, &[tar_path.to_owned()], codec, &opts).unwrap();
            let typed = scan(path, &opts, Request::List).unwrap().expect("ordinary TAR streams");
            assert_eq!(typed.entries, reference, "{codec} metadata");
            let mut shared = reference.clone();
            for entry in shared.iter_mut().filter(|e| !e.is_dir) {
                entry.method = format!("TAR + {codec}");
            }
            assert_eq!(list(path, &opts).unwrap(), shared);
            assert_eq!(preview_limited(path, "docs/note.txt", &opts, 5).unwrap(), b"hello");
            assert_eq!(scan(path, &opts, Request::Preview(&target, 5)).unwrap().unwrap().bytes.unwrap(), b"hello");
            assert!(preview_limited(path, "docs/note.txt", &opts, 4).is_err());
            test(path, &opts).unwrap();
            let bad = temporary.path().join(format!("bad.tar.{extension}"));
            let mut compressed = fs::read(&archive).unwrap();
            compressed.truncate(compressed.len() - 3);
            fs::write(&bad, compressed).unwrap();
            assert!(test(bad.to_str().unwrap(), &opts).is_err(), "outer {codec}");
        }

        let destination = temporary.path().join("selected");
        let selected = EngineOptions { selected: vec!["docs/note.txt".into()], ..opts };
        assert_eq!(extract(tar_path, destination.to_str().unwrap(), &selected).unwrap(), 1);
        assert_eq!(fs::read(destination.join("docs/note.txt")).unwrap(), b"hello");
        assert!(!destination.join("ignored.bin").exists());
    }

    #[test]
    fn compressed_tar_creation_streams_each_codec_and_publishes_only_when_both_finish() {
        let fixture = tempfile::tempdir().unwrap();
        let first = fixture.path().join("first.txt");
        let second = fixture.path().join("second.txt");
        fs::write(&first, b"one").unwrap();
        fs::write(&second, b"two").unwrap();
        let inputs = [first.display().to_string(), second.display().to_string()];
        let opts = EngineOptions::default();
        for (format, suffix) in [("tgz", "gz"), ("tbz2", "bz2"), ("txz", "xz")] {
            let output = fixture.path().join(format!("stream.tar.{suffix}"));
            let archive = output.to_str().unwrap();
            assert_eq!(create(archive, &inputs, format, &opts).unwrap(), vec![archive]);
            assert_eq!(preview(archive, "first.txt", &opts).unwrap(), b"one");
            assert_eq!(preview(archive, "second.txt", &opts).unwrap(), b"two");
            test(archive, &opts).unwrap();
            let exact = fs::read(&output).unwrap();
            assert!(create(archive, &inputs, format, &opts).is_err());
            assert_eq!(fs::read(&output).unwrap(), exact);
        }

        BEFORE_TAR_ENCODER.with(|hook| {
            let path = second.clone();
            hook.replace(Some(Box::new(move || fs::remove_file(path).unwrap())));
        });
        let failed = fixture.path().join("failed.tar.gz");
        assert!(create(failed.to_str().unwrap(), &inputs, "tgz", &opts).is_err());
        assert!(!failed.exists());
        assert_eq!(fs::read(first).unwrap(), b"one");
    }

    #[test]
    fn compressed_tar_parser_rejects_missing_inner_end_records_and_payload() {
        let opts = JobControl::new();
        let data = ordinary_tar();
        for bad in [&[][..], &data[..700], &data[..data.len()-512], &data[..data.len()-1]] {
            assert!(scan_stream(bad, &opts, Request::Test).is_err());
        }
        let mut corrupt = data.clone();
        corrupt[0] ^= 1;
        assert!(scan_stream(&corrupt[..], &opts, Request::Test).is_err());
        let mut garbage = data;
        *garbage.last_mut().unwrap() = 1;
        assert!(scan_stream(&garbage[..], &opts, Request::Test).is_err());
    }
}
