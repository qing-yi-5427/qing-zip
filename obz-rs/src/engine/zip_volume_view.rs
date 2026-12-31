use super::*;
use std::{
    cell::RefCell,
    io::{ErrorKind, Write},
};

#[cfg(windows)]
mod created;
#[cfg(windows)]
pub(super) use created::with_created;

thread_local! {
    static HINTS: RefCell<Vec<(PathBuf, String, Option<u64>)>> = const { RefCell::new(Vec::new()) };
    static ACTIVE: RefCell<Vec<PathBuf>> = const { RefCell::new(Vec::new()) };
    static VIEWS: RefCell<Vec<(PathBuf, PathBuf, Option<u32>)>> = const { RefCell::new(Vec::new()) };
}

struct Scope;
impl Drop for Scope {
    fn drop(&mut self) {
        ACTIVE.with(|paths| {
            paths.borrow_mut().pop();
        });
    }
}

struct ViewScope;
impl Drop for ViewScope {
    fn drop(&mut self) {
        VIEWS.with(|views| { views.borrow_mut().pop(); });
    }
}

struct HintScope;
impl Drop for HintScope {
    fn drop(&mut self) { HINTS.with(|hints| { hints.borrow_mut().pop(); }); }
}
// A scope hint is only a routing hint; the native worker re-proves the layout
// from the exact pinned handle it will read. Ordinary files incur no new probe.
pub(super) fn positioned_zip_hint(path: &Path) -> bool {
    HINTS.with(|hints| hints.borrow().iter().rev().find(|(input, _, _)| input == path)
        .filter(|(_, _, count)| count.is_some_and(|n| n <= 65536))
        .and_then(|(_,hint,_)| hint.strip_prefix("-tzip:s"))
        .and_then(|value| value.parse::<u64>().ok())
        .is_some_and(|limit| limit > 8 * 1024 * 1024))
}
pub(super) fn apply_read_hint(args: &mut Vec<String>) {
    if !matches!(args.first().map(String::as_str), Some("l" | "t" | "x" | "e")) { return; }
    // Match the exact captured family. Explicit choices in the argument
    // list always win, including a different codepage on a nested read.
    if let Some(stop) = args.iter().position(|arg| arg == "--") {
        if !args[..stop].iter().any(|arg| arg.starts_with("-mcp=")) {
            if let Some(page) = args.get(stop + 1).and_then(|path| VIEWS.with(|views| {
                views.borrow().iter().rev().find(|(_, fixed, _)| fixed == Path::new(path)).and_then(|view| view.2)
            })) {
                args.insert(1, format!("-mcp={page}"));
            }
        }
    }
    HINTS.with(|hints| {
        for (path, hint, _) in hints.borrow().iter().rev() {
            let Some(separator) = args.iter().position(|arg| arg == "--") else { break; };
            if args.get(separator + 1).is_some_and(|arg| Path::new(arg) == path) {
                if !args[..separator].iter().any(|arg| arg.starts_with("-t")) { args.insert(1, hint.clone()); }
                break;
            }
        }
    });
}
pub(super) fn with_hint<T>(input: PathBuf, hint: String, action: impl FnOnce() -> Result<T, String>) -> Result<T, String> {
    with_count_hint(input, hint, None, action)
}
fn with_count_hint<T>(input: PathBuf, hint: String, count: Option<u64>, action: impl FnOnce() -> Result<T, String>) -> Result<T, String> {
    HINTS.with(|hints| hints.borrow_mut().push((input.clone(), hint, count)));
    let _hint = HintScope;
    ACTIVE.with(|paths| paths.borrow_mut().push(input));
    let _scope = Scope;
    action()
}

fn numeric_zip(path: &Path, extension: &str) -> bool {
    extension.len() >= 3
        && extension.bytes().all(|b| b.is_ascii_digit())
        && path
            .file_stem()
            .map(Path::new)
            .and_then(Path::extension)
            .is_some_and(|ext| ext.eq_ignore_ascii_case("zip"))
}

fn disk_part(extension: &str) -> bool {
    let bytes = extension.as_bytes();
    bytes.len() >= 3
        && bytes[0].eq_ignore_ascii_case(&b'z')
        && bytes[1..].iter().all(u8::is_ascii_digit)
}

// For an ordinary ZIP the end record bounds the disk set. Treat an ambiguous
// end record as unknown rather than letting a second engine discover siblings.
pub(crate) struct SingleDisk {
    pub(crate) entries: u16,
    pub(crate) directory: u32,
    pub(crate) directory_size: u32,
    pub(crate) end_record: u64,
    pub(crate) zip64: bool,
}
pub(crate) fn single_disk_record(file: &mut File) -> Result<Option<SingleDisk>, String> {
    let length = file.metadata().map_err(|e| e.to_string())?.len();
    single_disk_record_from(file, length)
}
pub(crate) fn single_disk_record_from(
    file: &mut (impl Read + Seek),
    length: u64,
) -> Result<Option<SingleDisk>, String> {
    let tail_len = length.min(22 + 65535 + 20) as usize;
    file.seek(SeekFrom::End(-(tail_len as i64)))
        .map_err(|e| e.to_string())?;
    let mut tail = vec![0; tail_len];
    file.read_exact(&mut tail).map_err(|e| e.to_string())?;
    file.rewind().map_err(|e| e.to_string())?;
    let mut found = None;
    for (i, record) in tail.windows(22).enumerate().rev() {
        if &record[..4] != b"PK\x05\x06" {
            continue;
        }
        let comment = u16::from_le_bytes([record[20], record[21]]) as usize;
        if i + 22 + comment != tail.len() {
            continue;
        }
        if found.is_some() {
            return Ok(None);
        }
        let zip64 = i >= 20 && &tail[i - 20..i - 16] == b"PK\x06\x07";
        found = Some(SingleDisk {
            entries: zip_u16(record, 10),
            directory: zip_u32(record, 16),
            directory_size: zip_u32(record, 12),
            end_record: length - tail_len as u64 + i as u64,
            zip64,
        });
        if record[4..8] != [0; 4] || record[8..10] != record[10..12] {
            return Ok(None);
        }
        if zip64 {
            if tail[i - 16..i - 12] != [0; 4] || tail[i - 4..i] != [1, 0, 0, 0] {
                return Ok(None);
            }
        }
    }
    Ok(found)
}

fn single_disk(file: &mut File) -> Result<bool, String> {
    Ok(single_disk_record(file)?.is_some())
}

pub(super) fn require_editable(path: &Path) -> Result<Option<SingleDisk>, String> {
    let extension = path.extension().and_then(|s| s.to_str()).unwrap_or("");
    if numeric_zip(path, extension) || disk_part(extension) {
        return Err("updating split ZIP archives is unsupported".into());
    }
    if extension.eq_ignore_ascii_case("zip") {
        return single_disk_record(&mut *crate::engine_stream::pin(path)?)?
            .map(Some).ok_or_else(|| "updating split or incomplete ZIP archives is unsupported".into());
    }
    Ok(None)
}

fn open_part(path: &Path) -> Result<Option<File>, String> {
    match crate::engine_stream::open_source_leaf(path) {
        Ok(file) => Ok(Some(file)),
        Err(e) if e.kind() == ErrorKind::NotFound => Ok(None),
        Err(e) => Err(format!("cannot open ZIP volume {}: {e}", path.display())),
    }
}

// Share the exact contiguous family (including self-extracting first
// disks) between review credentials and the private decoder view.
fn open_family(input: &Path, numeric: bool, ctl: &JobControl) -> Result<Vec<(PathBuf, File)>, String> {
    let mut parts = Vec::new();
    let stem = input
        .file_stem()
        .and_then(|s| s.to_str())
        .ok_or("invalid ZIP volume name")?;
    for index in 1..=65536u32 {
        ctl.check()?;
        let part = if numeric {
            input.with_file_name(format!("{stem}.{index:03}"))
        } else {
            input.with_extension(format!("z{index:02}"))
        };
        match open_part(&part)? {
            Some(file) => parts.push((part, file)),
            None if index == 1 && !numeric => {
                // The ZIP handler also accepts a self-extracting first disk.
                if let Some(file) = open_part(&input.with_extension("exe"))? {
                    parts.push((input.with_extension("exe"), file));
                } else {
                    break;
                }
            }
            None => break,
        }
        if index == 65536 {
            return Err("too many ZIP volumes".into());
        }
    }
    if !numeric {
        let terminal = input.with_extension("zip");
        let file = open_part(&terminal)?.ok_or("missing final ZIP volume")?;
        parts.push((terminal, file));
    }
    let requested = input.file_name().ok_or("ZIP volume has no filename")?;
    if !parts.iter().any(|(p, _)| {
        p.file_name()
            .is_some_and(|n| n.eq_ignore_ascii_case(requested))
    }) {
        return Err("ZIP volume is outside the contiguous family".into());
    }
    Ok(parts)
}

#[cfg(windows)]
pub(super) fn review_parts(input: &Path, file: &mut File, ctl: &JobControl) -> Result<Vec<(PathBuf, File)>, String> {
    let ext = input.extension().and_then(|e| e.to_str()).unwrap_or("");
    let numeric = numeric_zip(input, ext);
    if !numeric && !disk_part(ext) && (!ext.eq_ignore_ascii_case("zip") || single_disk(file)?) {
        return Ok(Vec::new());
    }
    open_family(input, numeric, ctl)
}

pub(crate) fn with_source<T>(
    path: &str,
    opts: &EngineOptions,
    action: impl FnOnce(&str) -> Result<T, String>,
) -> Result<T, String> {
    let ctl = control(opts);
    ctl.check()?;
    let input = Path::new(path);
    let ext = input.extension().and_then(|e| e.to_str()).unwrap_or("");
    let numeric = numeric_zip(input, ext);
    let input = absolute(path)?;
    if let Some(fixed) = VIEWS.with(|views| {
        views.borrow().iter().rev().find(|(source, _, _)| *source == input)
            .map(|(_, snapshot, _)| snapshot.clone())
    }) {
        return action(fixed.to_str().ok_or("invalid ZIP snapshot path")?);
    }
    if ACTIVE.with(|paths| paths.borrow().contains(&input)) {
        return action(path);
    }
    let mut anchor = crate::engine_stream::pin(&input)?;
    if !numeric && !disk_part(ext) {
        if let Some(format) = zip_input_probe::signature(&mut anchor)? {
            return with_hint(input, format!("-t{format}"), || action(path));
        }
        let mut head = [0u8; 8];
        let read = anchor.read(&mut head).map_err(|e| e.to_string())?;
        anchor.rewind().map_err(|e| e.to_string())?;
        if read >= 4 && &head[..4] == b"PK\x03\x04" && single_disk(&mut anchor)? {
            ACTIVE.with(|paths| paths.borrow_mut().push(input));
            let _scope = Scope;
            return action(path);
        }
        let deep = !zip_input_probe::known_native_family(&head[..read])
            && ["zip", "zipx", "7z", "rar", "exe"].iter().any(|value| ext.eq_ignore_ascii_case(value));
        if let Some((limit, count)) = zip_input_probe::scoped_search_hint(&mut anchor, &ctl, deep)? {
            return with_count_hint(input, format!("-tzip:s{limit}"), Some(count), || action(path));
        }
        if !ext.eq_ignore_ascii_case("zip") { return action(path); }
    }
    if ext.eq_ignore_ascii_case("zip") && single_disk(&mut anchor)? {
        ACTIVE.with(|paths| paths.borrow_mut().push(input));
        let _scope = Scope;
        return action(path);
    }
    let mut parts = open_family(&input, numeric, &ctl)?;
    let requested = input.file_name().ok_or("ZIP volume has no filename")?;
    // The console opens siblings by name at several stages. Give it only the
    // captured family, with no names a concurrent source-directory writer can add.
    let stage = private_family(&input, &mut parts, &ctl)?;
    let fixed = stage.path().join(requested);
    let detected_page = if numeric && opts.codepage.is_none() {
        crate::zip_names::detect_parts(&mut parts, &ctl).codepage(opts)
    } else { None };
    ctl.check()?;
    // Re-entrant listing, preview and export calls using either spelling see
    // the same pinned family. The aliases vanish before its stage or pins.
    VIEWS.with(|views| views.borrow_mut().push((input.clone(), fixed.clone(), detected_page)));
    let _view = ViewScope;
    ACTIVE.with(|paths| paths.borrow_mut().push(fixed.clone()));
    let _scope = Scope;
    action(fixed.to_str().ok_or("invalid ZIP snapshot path")?)
}

fn private_family(
    input: &Path,
    parts: &mut [(PathBuf, File)],
    ctl: &JobControl,
) -> Result<StagingDir, String> {
    let mut guards = CheckedDirectories::default();
    #[cfg(windows)]
    if let Some(parent) = input.parent() {
        // A private same-volume namespace avoids copying the compressed bytes.
        // Never change permissions/attributes on any hard link to the source.
        if parts
            .iter()
            .all(|(_, f)| f.metadata().is_ok_and(|m| !m.permissions().readonly()))
        {
            if let Ok(stage) = new_fallback_stage(parent, &mut guards) {
                let mut linked = true;
                for (part, pinned) in parts.iter() {
                    ctl.check()?;
                    let alias = stage
                        .path()
                        .join(part.file_name().ok_or("missing ZIP volume name")?);
                    if fs::hard_link(part, &alias).is_err() {
                        linked = false;
                        break;
                    }
                    let check = crate::engine_stream::open_source_leaf(&alias)
                        .map_err(|e| e.to_string())?;
                    if directory_identity(&check)? != directory_identity(pinned)? {
                        return Err("ZIP volume identity changed".into());
                    }
                }
                if linked {
                    return Ok(stage);
                }
            }
        }
    }
    copy_family(parts, ctl)
}

fn copy_family(parts: &mut [(PathBuf, File)], ctl: &JobControl) -> Result<StagingDir, String> {
    let mut guards = CheckedDirectories::default();
    #[cfg(all(windows, target_pointer_width = "64"))]
    {
        let required = parts.iter().try_fold(0u64, |size, (_, file)| {
            let bytes = file.metadata().map_err(|error| error.to_string())?.len();
            size.checked_add(bytes).ok_or_else(|| "volume snapshot size overflow".to_owned())
        })?;
        if !has_stage_space(&std::env::temp_dir(), required) {
            return Err("临时磁盘空间不足，无法读取归档副本。请释放临时磁盘空间。".into());
        }
    }
    let stage = new_fallback_stage(&std::env::temp_dir(), &mut guards)?;
    let mut scratch = vec![0u8; 1024 * 1024];
    for (part, file) in parts {
        let target = stage
            .path()
            .join(part.file_name().ok_or("missing volume name")?);
        file.rewind().map_err(|e| e.to_string())?;
        let mut output = File::options()
            .write(true)
            .create_new(true)
            .open(target)
            .map_err(|e| e.to_string())?;
        loop {
            ctl.check()?;
            let n = file.read(&mut scratch).map_err(|e| e.to_string())?;
            if n == 0 {
                break;
            }
            output.write_all(&scratch[..n]).map_err(|e| e.to_string())?;
        }
    }
    Ok(stage)
}
#[cfg(test)]
#[cfg(windows)]
mod tests {
    use super::*;

    #[test]
    fn numbered_zip_reuses_one_pinned_view_for_nested_original_path_reads() {
        let temp = tempfile::tempdir().unwrap();
        let first = temp.path().join("sample.zip.001");
        let second = temp.path().join("sample.zip.002");
        fs::write(&first, b"one").unwrap();
        fs::write(&second, b"two").unwrap();
        let path = first.to_str().unwrap();
        let opts = EngineOptions::default();
        let resolved = with_source(path, &opts, |fixed| {
            assert_ne!(Path::new(fixed), first);
            assert_eq!(fs::read(fixed).unwrap(), b"one");
            assert_eq!(fs::read(Path::new(fixed).with_extension("002")).unwrap(), b"two");
            with_source(path, &opts, |nested| {
                assert_eq!(nested, fixed);
                assert!(File::options().write(true).open(&second).is_err());
                Ok(())
            })?;
            Ok(PathBuf::from(fixed))
        }).unwrap();
        assert!(!resolved.exists());
        assert_eq!(fs::read(first).unwrap(), b"one");
        assert_eq!(fs::read(second).unwrap(), b"two");
    }

    #[test]
    fn read_hint_does_not_interpret_literal_member_names_as_switches() {
        let path = PathBuf::from("C:/archive.zip");
        with_hint(path.clone(), "-tzip:s20000000".into(), || {
            let mut args = vec!["x".into(), "--".into(), path.display().to_string(), "-test.txt".into()];
            apply_read_hint(&mut args);
            assert_eq!(args[1], "-tzip:s20000000");
            let mut other = vec!["x".into(), "--".into(), "C:/other.zip".into(), path.display().to_string()];
            apply_read_hint(&mut other);
            assert_eq!(other[1], "--");
            let mut explicit = vec!["l".into(), "-t7z".into(), "--".into(), path.display().to_string()];
            apply_read_hint(&mut explicit);
            assert_eq!(explicit.len(), 4);
            Ok(())
        }).unwrap();
    }

    #[test]
    fn native_count_hint_only_excludes_jobs_and_keeps_console_search() {
        let path = PathBuf::from("C:/archive.zip");
        for count in [None, Some(1), Some(65536), Some(65537)] {
            with_count_hint(path.clone(), "-tzip:s20000000".into(), count, || {
                assert_eq!(positioned_zip_hint(&path), count.is_some_and(|n|n <= 65536));
                let mut args = vec!["l".into(),"--".into(),path.display().to_string()];
                apply_read_hint(&mut args);
                assert_eq!(args[1],"-tzip:s20000000");
                assert!(!positioned_zip_hint(Path::new("C:/other.zip")));
                Ok(())
            }).unwrap();
            assert!(!positioned_zip_hint(&path));
        }
        with_count_hint(path.clone(), "-tzip:s20000000".into(), Some(1), || {
            assert!(positioned_zip_hint(&path));
            with_count_hint(path.clone(), "-tzip:s20000000".into(), Some(65537), || {
                assert!(!positioned_zip_hint(&path)); Ok(())
            })?;
            assert!(positioned_zip_hint(&path)); Ok(())
        }).unwrap();
        assert!(!positioned_zip_hint(&path));
    }

    fn fixture(numeric: bool, readonly: bool) {
        let dir = tempfile::tempdir().unwrap();
        let names = if numeric {
            ["set.zip.001", "set.zip.002", "set.zip.003"]
        } else {
            ["set.z01", "set.z02", "set.zip"]
        };
        let next = if numeric { "set.zip.004" } else { "set.z03" };
        let first = dir.path().join(names[0]);
        for (i, name) in names.iter().enumerate() {
            let path = dir.path().join(name);
            fs::write(&path, [i as u8; 64]).unwrap();
            if readonly {
                let mut perms = fs::metadata(&path).unwrap().permissions();
                perms.set_readonly(true);
                fs::set_permissions(path, perms).unwrap();
            }
        }
        let source = if numeric {
            first
        } else {
            dir.path().join(names[2])
        };
        with_source(
            source.to_str().unwrap(),
            &EngineOptions::default(),
            |view| {
                let private = Path::new(view).parent().unwrap();
                assert_ne!(private, dir.path());
                for (i, name) in names.iter().enumerate() {
                    let original = dir.path().join(name);
                    assert!(File::options().write(true).open(&original).is_err());
                    assert!(fs::rename(&original, dir.path().join("moved")).is_err());
                    assert_eq!(fs::read(private.join(name)).unwrap(), vec![i as u8; 64]);
                }
                fs::write(dir.path().join(next), b"later").unwrap();
                assert!(!private.join(next).exists());
                with_source(view, &EngineOptions::default(), |nested| {
                    assert_eq!(nested, view);
                    Ok(())
                })
            },
        )
        .unwrap();
        assert_eq!(fs::read_dir(dir.path()).unwrap().count(), 4);
        for (i, name) in names.iter().enumerate() {
            let path = dir.path().join(name);
            let mut perms = fs::metadata(&path).unwrap().permissions();
            assert_eq!(perms.readonly(), readonly);
            assert_eq!(fs::read(&path).unwrap(), vec![i as u8; 64]);
            if readonly {
                perms.set_readonly(false);
                fs::set_permissions(&path, perms).unwrap();
            }
            assert!(File::options().write(true).open(&path).is_ok());
        }
    }

    #[test]
    fn numbered_zip_view_excludes_late_parts_and_holds_the_whole_source() {
        fixture(true, false);
    }
    #[test]
    fn spanned_zip_view_excludes_late_parts_and_holds_the_whole_source() {
        fixture(false, false);
    }
    #[test]
    fn readonly_zip_volumes_keep_attributes_and_leave_no_temporary_links() {
        fixture(false, true);
    }
}
