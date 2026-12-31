//! The worker receives no output paths. Large files use one parent-granted
//! handle per decoder. Verified small files can travel in bounded batches.
use super::*;
use std::sync::atomic::AtomicUsize;

const ROLLBACK_FILES: usize = 4096;
const SMALL_LIMIT: u32 = 512 * 1024;
const COPY_BUDGET: u32 = 128 * 1024;
const BATCH_ITEMS: usize = 256;
const BATCH_LIMIT: usize = 2 * 1024 * 1024;

#[repr(C)]
#[derive(Default)]
struct WorkerIoCounters {
    read_operations: u64,
    write_operations: u64,
    other_operations: u64,
    read_bytes: u64,
    write_bytes: u64,
    other_bytes: u64,
}

#[link(name = "kernel32")]
extern "system" {
    fn GetProcessIoCounters(
        process: std::os::windows::io::RawHandle,
        counters: *mut WorkerIoCounters,
    ) -> i32;
}

pub(in crate::engine) struct Pending {
    session: Session,
    _runtime: Vec<crate::engine_stream::PinnedSource>,
    _image: crate::engine_stream::PinnedSource,
    pub(in crate::engine) volumes: rar_listing::NamedPins,
    nonce: [u8; 16],
    mode: u32,
    parallel: bool,
    selected_only: bool,
    batch_capable: bool,
    pub(in crate::engine) conflicts: Vec<zip_projection::Conflict>,
}

impl Pending {
    pub(in crate::engine) fn is_zip(&self) -> bool { self.mode == 2 }
}

pub(in crate::engine) fn prepare(
    path: &Path,
    source: &mut File,
    opts: &EngineOptions,
    ctl: &JobControl,
) -> Result<Option<(Vec<Entry>, Pending)>, String> {
    prepare_protocol(path, source, opts, ctl, true)
}

fn prepare_protocol(
    path: &Path,
    source: &mut File,
    opts: &EngineOptions,
    ctl: &JobControl,
    extensions: bool,
) -> Result<Option<(Vec<Entry>, Pending)>, String> {
    let probe = PhaseTimer::new("direct-extract-probe");
    // A legacy name table must be opened with the same code page as the
    // ordinary listing. Never downgrade an explicit mapping on old helpers.
    if opts.codepage.is_some_and(|cp| !extensions || opts.password.is_some()
        || !matches!(cp, 65001 | 936 | 950 | 932 | 949 | 437 | 866))
        || crate::machine_policy::scope().restricted()
        || !using_process_token()
    {
        return Ok(None);
    }
    let mut bounded_directory = true;
    let (mode, volumes) =
        if let Some((format, volumes)) = rar_listing::direct_volumes(path, source, ctl)? {
            (if format == 5 { 3u32 } else { 4u32 }, volumes)
        } else if !zip_volume_view::positioned_zip_hint(path) {
            if zip_input_probe::signature(source)? == Some("7z") {
                (1, Vec::new())
            } else {
                let mut magic = [0; 4];
                if source.read_exact(&mut magic).is_ok() && magic == *b"PK\x03\x04" {
                    let Some(layout) = zip_input_probe::list_layout(source, ctl)? else {
                        return Ok(None);
                    };
                    if layout.first_local != 0 || layout.count == 0 || layout.count > 512_000 {
                        return Ok(None);
                    }
                    // Each independent handler reopens the directory, including
                    // comments and extra fields that are absent from the names.
                    bounded_directory = layout.directory_size <= 8 * 1024 * 1024;
                    (2, Vec::new())
                } else {
                    source.rewind().map_err(|e| e.to_string())?;
                    return Ok(None);
                }
            }
        } else {
            return Ok(None);
        };
    if opts.codepage.is_some() && (mode != 2 || !volumes.is_empty()) {
        return Ok(None);
    }
    let Some(runtime) = runtime_dir()? else {
        return Ok(None);
    };
    let exe = std::env::current_exe()
        .map_err(|e| e.to_string())?
        .with_file_name("qzip.exe");
    #[cfg(test)]
    let exe = if exe.is_file() {
        exe
    } else {
        exe.parent().unwrap().parent().unwrap().join("qzip.exe")
    };
    let helper = exe.with_file_name("qzip-worker.exe");
    let exe = if helper.is_file() { helper } else { exe };
    if !exe.is_file() {
        return Ok(None);
    }
    base("x", opts)?;
    let image = crate::engine_stream::pin(&exe)?;
    let mut nonce = [0; 16];
    if unsafe { BCryptGenRandom(std::ptr::null_mut(), nonce.as_mut_ptr(), 16, 2) } < 0 {
        return Err("direct extraction worker nonce failed".into());
    }
    drop(probe);
    let _timer = PhaseTimer::new("direct-extract-manifest");
    let selected_only = extensions && mode == 2 && volumes.is_empty() && !opts.selected.is_empty()
        && opts.password.is_none() && opts.threads.is_none()
        && (opts.zip_salvage || (opts.overwrite != "skip" && opts.verification_capture.is_some()
            && opts.verification_reuse.as_ref().is_some_and(|proof| proof.is_zip())));
    let batch_capable = extensions && !selected_only && opts.codepage.is_none()
        && bounded_directory
        && opts.password.is_none()
        && volumes.is_empty()
        && (opts.selected.is_empty() || (mode == 2 && opts.threads.is_none()));
    // Bounded transport and independent decoder lanes are separate capabilities.
    // Keep the SDK thread limit and its ACK on explicitly capped jobs.
    let parallel = batch_capable && opts.threads.is_none();
    let mut pending = Pending {
        session: Session::start_reader(&exe, 3, true)?,
        _runtime: Vec::new(),
        _image: image,
        volumes,
        nonce,
        mode,
        parallel,
        selected_only,
        batch_capable,
        conflicts: Vec::new(),
    };
    pending._runtime = pin_runtime(&runtime, ctl)?;
    let leaf = match mode {
        1 => OsStr::new("input.7z"),
        2 => OsStr::new("input.zip"),
        _ => path.file_name().ok_or("RAR source has no filename")?,
    };
    let mut request = nonce.to_vec();
    wide(&mut request, runtime.as_os_str())?;
    let child = &pending.session.child;
    request.extend_from_slice(
        &duplicate(child, unsafe { GetCurrentProcess() }, 0x100000)?.to_le_bytes(),
    );
    request.extend_from_slice(&((pending.volumes.len() + 1) as u32).to_le_bytes());
    for (name, file) in std::iter::once((leaf, &*source)).chain(
        pending
            .volumes
            .iter()
            .map(|(name, file)| (OsStr::new(name), &**file)),
    ) {
        request.extend_from_slice(&duplicate(child, file.as_raw_handle(), 0x100081)?.to_le_bytes());
        request.extend_from_slice(
            &file
                .metadata()
                .map_err(|e| e.to_string())?
                .len()
                .to_le_bytes(),
        );
        wide(&mut request, name)?;
    }
    let password = opts.password.as_deref().unwrap_or_default();
    let units = password.encode_utf16().count();
    if units > MAX_PASSWORD_UNITS {
        return Err("password input length exceeds limit".into());
    }
    request.extend_from_slice(&(units as u32).to_le_bytes());
    request.extend_from_slice(&(mode + 9).to_le_bytes());
    let threads = opts.threads;
    request.extend_from_slice(&threads.unwrap_or(0).to_le_bytes());
    if let Some(codepage) = opts.codepage {
        // Single-handler protocols 7 and 8 preserve the verified directory
        // order even when the worker's default OEM page differs.
        request.extend_from_slice(&(if selected_only { 8u32 } else { 7u32 }).to_le_bytes());
        request.extend_from_slice(&codepage.to_le_bytes());
    } else if selected_only {
        request.extend_from_slice(&6u32.to_le_bytes());
    } else if parallel {
        // Negotiate per-entry batching before any output grant. Old helpers
        // reject these versions at startup, where retry is still safe.
        request.extend_from_slice(&4u32.to_le_bytes());
    } else if batch_capable {
        request.extend_from_slice(&5u32.to_le_bytes());
    }
    ctl.set("listing", None, "Reading archive directory");
    pending.session.send(11, request, ctl)?;
    if units != 0 {
        pending.session.send(6, SecretFrame::new(password), ctl)?;
    }
    let mut thread_ack = threads.is_none();
    let mut password_requested = false;
    while let Some((kind, body)) = pending.session.next(ctl)? {
        let mut data = Fields(&body);
        if data.take(16)? != nonce {
            return Err("direct extraction worker identity mismatch".into());
        }
        match kind {
            7 => {
                data.end()?;
                password_requested = true;
            }
            8 if !thread_ack => {
                if Some(data.u32()?) != threads {
                    return Err("worker thread limit mismatch".into());
                }
                data.end()?;
                thread_ack = true;
            }
            26 if thread_ack => {
                let _timer = PhaseTimer::new("direct-manifest-parse");
                let Some(mut entries) = full_worker::direct_manifest(&body, &nonce, mode == 2)? else {
                    return Ok(None);
                };
                if mode == 2 {
                    pending.conflicts = zip_projection::project(&mut entries)?;
                }
                if selected_only && !opts.zip_salvage {
                    let trusted = pending.conflicts.is_empty() && opts.verification_reuse.as_ref().is_some_and(|p|
                        p.matches(path.to_str().unwrap_or_default(), source, &[], &entries, opts)
                            && opts.verification_capture.as_ref().is_some_and(|c| c.begin_reuse(p.clone(), ctl)));
                    if !trusted {
                        if let Some(proof) = &opts.verification_reuse { proof.revoke(); }
                        // This worker is still waiting for the manifest ACK.
                        // Retry full verification without sending any grants.
                        drop(pending);
                        source.rewind().map_err(|e| e.to_string())?;
                        let fresh = EngineOptions { verification_reuse: None, ..opts.clone() };
                        return prepare_protocol(path, source, &fresh, ctl, true);
                    }
                }
                if password_requested && units != 0 {
                    if let Some(evidence) = &opts.extraction_password_use {
                        evidence.confirm();
                    }
                }
                return Ok(Some((entries, pending)));
            }
            // No output paths or handles have been granted. Reuse the legacy
            // route for unsupported layouts and its format/password diagnostics.
            5 => {
                if PhaseTimer::enabled() {
                    eprintln!(
                        "OA_DIRECT_EXTRACT manifest_declined mode={mode} {}",
                        terminal_description(data)?
                    );
                }
                ctl.check()?;
                return Ok(None);
            }
            _ => return Err("unexpected direct extraction manifest response".into()),
        }
    }
    // A previous helper rejects trailing request fields with exit code 3.
    // Retry only that pre-manifest rejection, without any new capabilities.
    // Never retry a decoder failure after the manifest or an output grant.
    if (opts.codepage.is_some() || batch_capable || (selected_only && !opts.zip_salvage)) && pending.session.wait_exit(ctl)? == 3 {
        if opts.codepage.is_some() { return Ok(None); }
        drop(pending);
        source.rewind().map_err(|e| e.to_string())?;
        return prepare_protocol(path, source, opts, ctl, false);
    }
    Err("direct extraction worker exited before manifest".into())
}

struct Terminal {
    result: u32,
    outcome: u32,
    count: usize,
    completed: usize,
    errors: [u32; 2],
    open: u32,
    decoded: u64,
    written: u64,
    code: i32,
    reason: String,
}
fn terminal(mut data: Fields<'_>) -> Result<Terminal, String> {
    let result = data.u32()?;
    let outcome = data.u32()?;
    let count = data.u32()? as usize;
    let completed = data.u32()? as usize;
    let errors = [data.u32()?, data.u32()?];
    let open = data.u32()?;
    let decoded = data.u64()?;
    let written = data.u64()?;
    let code = data.u32()? as i32;
    let length = data.u32()? as usize;
    if length > 192 {
        return Err("invalid direct extraction receipt".into());
    }
    let reason = std::str::from_utf8(data.take(length)?)
        .map_err(|_| "invalid direct extraction receipt")?
        .to_owned();
    data.end()?;
    Ok(Terminal {
        result,
        outcome,
        count,
        completed,
        errors,
        open,
        decoded,
        written,
        code,
        reason,
    })
}
fn terminal_description(data: Fields<'_>) -> Result<String, String> {
    let receipt = terminal(data)?;
    Ok(format!("({:#010x}): {}", receipt.result, receipt.reason))
}

/// A regular existing destination stays shared. Every newly opened child is
/// created relative to a pinned, non-reparse parent with NTFS FILE_CREATE.
fn checked_parent(parent: &Path, guards: &mut CheckedDirectories) -> Result<File, String> {
    guards.check(parent)?;
    let file = File::options()
        .access_mode(0x200a0)
        .share_mode(3)
        .custom_flags(0x02200000)
        .open(parent)
        .map_err(|e| e.to_string())?;
    if let Some((pin, _)) = guards.held.get(parent) {
        // The earlier pin denies delete sharing. Compare the freshly opened
        // publication handle with it, including live attributes on both.
        // Opening the same path a third time adds no identity information.
        let (expected, pinned_attrs) = directory_identity_and_attributes(pin)?;
        let (actual, attrs) = directory_identity_and_attributes(&file)?;
        if actual != expected || attrs & 0x410 != 0x10 || pinned_attrs & 0x410 != 0x10 {
            return Err("direct output parent identity changed".into());
        }
    } else {
        validate_transaction_root(&file, parent)?;
    }
    Ok(file)
}

pub(in crate::engine) enum Destination {
    Existing,
    Claim(PathBuf),
    // Verify every member, but only grant private stage handles for this mask.
    Stage(Vec<bool>),
}

enum Output {
    Public(crate::private_stage::PrivateOutputFile),
    Stage(File),
}
impl Output {
    fn file(&self) -> &File {
        match self {
            Self::Public(file) => file.as_file(),
            Self::Stage(file) => file,
        }
    }
}

pub(in crate::engine) fn eligible_destination(
    dest: &Path,
    entries: &[&Entry],
    guards: &mut CheckedDirectories,
    ctl: &JobControl,
) -> Result<Option<Destination>, String> {
    // Keep path forms that do not admit the ordinary, pinned-disk check on the
    // compatibility path. No direct output has been granted at this point.
    if attribute_query_path(dest).is_none() {
        return Ok(None);
    }
    let mut claim = None;
    let volume_dir = loop {
        let current = claim
            .map_or(Some(dest), Path::parent)
            .ok_or("missing output parent")?;
        match fs::symlink_metadata(current) {
            Ok(meta) if meta.is_dir() => break current,
            Ok(_) => return Ok(None),
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => claim = Some(current),
            Err(error) => return Err(error.to_string()),
        }
    };
    let Ok(volume) = checked_parent(volume_dir, guards) else {
        return Ok(None);
    };
    if !crate::private_stage::direct_output_supported(&volume) {
        return Ok(None);
    }
    if let Some(claim) = claim {
        return Ok(Some(Destination::Claim(claim.to_owned())));
    }
    let mut parents = HashSet::new();
    for entry in entries {
        ctl.check()?;
        let target = dest.join(validate_name(&entry.name)?);
        let parent = target.parent().ok_or("missing direct output parent")?;
        if parents.insert(parent.to_owned()) {
            guards.check(parent)?;
        }
        match fs::symlink_metadata(&target) {
            Ok(meta) if entry.is_dir && meta.is_dir() => guards.check(&target)?,
            Ok(_) => return Ok(None),
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => (),
            Err(error) => return Err(error.to_string()),
        }
    }
    Ok(Some(Destination::Existing))
}

#[derive(Default)]
struct Parents {
    pinned: HashMap<PathBuf, Arc<File>>,
    recent: HashMap<PathBuf, Arc<File>>,
}

fn output_target(
    entry: &Entry,
    dest: &Path,
    parents: &mut Parents,
    guards: &mut CheckedDirectories,
) -> Result<(PathBuf, Arc<File>), String> {
    let target = dest.join(validate_name(&entry.name)?);
    let path = target.parent().ok_or("missing direct output parent")?;
    if let Some(file) = parents
        .pinned
        .get(path)
        .or_else(|| parents.recent.get(path))
    {
        let parent = file.clone();
        return Ok((target, parent));
    }
    if !guards.pinned(path) {
        guards.create_dirs(path)?;
    }
    guards.allow_publication(path)?;
    let parent = Arc::new(checked_parent(path, guards)?);
    // Keep a stable working set across batches. A traversal over slightly
    // more than the handle budget must not evict every frequently used path.
    if parents.pinned.len() < 768 {
        parents.pinned.insert(path.to_owned(), parent.clone());
    } else {
        if parents.recent.len() == 256 {
            parents.recent.clear();
        }
        parents.recent.insert(path.to_owned(), parent.clone());
    }
    Ok((target, parent))
}

fn open_output(
    target: &Path,
    parent: &File,
) -> Result<crate::private_stage::PrivateOutputFile, String> {
    // FILE_CREATE relative to the retained, non-reparse parent. A foreign
    // leaf appearing after preflight is never overwritten.
    crate::private_stage::create_direct_output(
        target.parent().ok_or("missing direct output parent")?,
        parent,
        target.file_name().ok_or("missing direct output name")?,
    )
}

fn finish_output(
    output: &mut crate::private_stage::PrivateOutputFile,
    entry: &Entry,
    zone: Option<&crate::motw::ZoneIdentifier>,
) -> Result<(), String> {
    if output
        .as_file()
        .metadata()
        .map_err(|e| e.to_string())?
        .len()
        != entry.size
    {
        return Err(format!("decoded size differs for {}", entry.name));
    }
    crate::motw::apply_to_file(output.as_file(), zone)?;
    restore_open_file_metadata(output.as_file(), entry)
}

// Estimate the saved round trips, including nonce/index framing. Spend a
// bounded byte budget on copying: a run of slightly larger members gradually
// shifts to direct handles, instead of dropping the entire batch at 64 KiB.
// The mask is a transport decision, never an output selection.
fn batch_plan(sizes: impl ExactSizeIterator<Item = Option<u64>>) -> Vec<u8> {
    const MIN_SAVINGS: usize = 16;
    if sizes.len() <= MIN_SAVINGS { return Vec::new(); }
    let mut plan = Vec::with_capacity(sizes.len());
    let (mut credit, mut items, mut frames) = (0u32, 0usize, 0usize);
    let (mut used, mut in_frame) = (16usize, 0usize);
    for size in sizes {
        let mut inline = false;
        if let Some(bytes) = size.filter(|&s| s <= u64::from(SMALL_LIMIT)) {
            let size = bytes as u32;
            credit = (credit + COPY_BUDGET.min(SMALL_LIMIT - size)).min(SMALL_LIMIT);
            if size <= credit {
                credit -= size;
                inline = true;
                if in_frame == BATCH_ITEMS || used + 4 + size as usize > BATCH_LIMIT {
                    used = 16;
                    in_frame = 0;
                }
                if in_frame == 0 { frames += 1; }
                in_frame += 1;
                used += 4 + size as usize;
                items += 1;
            }
        }
        plan.push(u8::from(inline));
    }
    if items - frames >= MIN_SAVINGS { plan } else { Vec::new() }
}

#[cfg(test)]
mod batch_plan_tests {
    use super::*;
    #[test]
    fn estimate_counts_only_useful_frames_and_spreads_medium_files() {
        let count = |n, size| batch_plan(std::iter::repeat_n(Some(size), n)).into_iter().map(usize::from).sum::<usize>();
        for size in [0, 65_535, 65_536, 65_537, 120 * 1024, 128 * 1024] {
            assert_eq!(count(256, size), 256);
        }
        assert!(count(256, 131_073) >= 250);
        assert_eq!(count(256, 256 * 1024), 128);
        assert_eq!(count(256, 512 * 1024), 0);
        assert_eq!(count(16, 1), 0);
        let mut mixed = vec![Some(20); 300];
        mixed[133] = Some(u64::MAX);
        mixed[37] = None;
        let mask = batch_plan(mixed.into_iter());
        assert_eq!(mask.len(), 300);
        assert_eq!((mask[133], mask[37], mask[134]), (0, 0, 1));
    }
}

// No untrusted length or path accompanies an item. The manifest fixes both.
// Validate the complete frame before granting its first output.
fn parse_batch<'a>(
    mut data: Fields<'a>,
    entries: &[Entry],
    seen: &mut [bool],
    inline: &[u8],
) -> Result<Vec<(usize, &'a [u8])>, String> {
    if data.0.is_empty() || data.0.len() > BATCH_LIMIT - 16 {
        return Err("invalid direct batch size".into());
    }
    let mut items = Vec::new();
    while !data.0.is_empty() {
        let index = data.u32()? as usize;
        let entry = entries.get(index).ok_or("invalid direct batch index")?;
        if items.len() == BATCH_ITEMS
            || entry.is_dir
            || entry.encrypted
            || entry.size > u64::from(SMALL_LIMIT)
            || inline.get(index) != Some(&1)
            || seen[index]
        {
            return Err("unexpected direct batch member".into());
        }
        let bytes = data.take(entry.size as usize)?;
        if !entry.crc.is_empty()
            && u32::from_str_radix(&entry.crc, 16).ok() != Some(crc32fast::hash(bytes))
        {
            return Err("archive CRC verification failed".into());
        }
        seen[index] = true;
        items.push((index, bytes));
    }
    Ok(items)
}

struct InlineOutput<'a> {
    entry: &'a Entry,
    data: &'a [u8],
    target: PathBuf,
    parent: Arc<File>,
}

fn publish_batch(
    items: &[InlineOutput<'_>],
    ctl: &JobControl,
    journal: &PublicationJournal,
    released: &AtomicUsize,
    zone: Option<&crate::motw::ZoneIdentifier>,
    workers: usize,
) -> Result<(), String> {
    // SDK callbacks often arrive sorted by folder. Interleave independent
    // parents so writers don't all contend on the same directory index.
    let mut groups = HashMap::new();
    let ids = items
        .iter()
        .map(|item| {
            let next = groups.len();
            *groups.entry(Arc::as_ptr(&item.parent)).or_insert(next)
        })
        .collect::<Vec<_>>();
    let order = round_robin_publication_order(&ids);
    let next = AtomicUsize::new(0);
    let stopped = AtomicBool::new(false);
    let write = || -> Result<(), String> {
        while !stopped.load(Ordering::Acquire) {
            ctl.check()?;
            let Some(&index) = order.get(next.fetch_add(1, Ordering::Relaxed)) else {
                break;
            };
            let item = &items[index];
            let mut output = open_output(&item.target, &item.parent)?;
            output
                .as_file_mut()
                .write_all(item.data)
                .map_err(|e| e.to_string())?;
            finish_output(&mut output, item.entry, zone)?;
            ctl.check()?;
            if stopped.load(Ordering::Acquire) {
                break;
            }
            drop(output.commit_owned(&item.target, journal)?);
            if journal.retain_latest(ROLLBACK_FILES) {
                released.fetch_add(1, Ordering::Relaxed);
            }
        }
        Ok(())
    };
    if workers == 1 {
        return write();
    }
    // No decoder has a handle to these items. Join every writer, including
    // on cancellation or spawn failure, before the outer journal can unwind.
    thread::scope(|scope| {
        let mut threads = Vec::new();
        let mut result = Ok(());
        for _ in 0..workers.min(items.len()) {
            match thread::Builder::new().spawn_scoped(scope, || {
                let result = std::panic::catch_unwind(std::panic::AssertUnwindSafe(write))
                    .unwrap_or_else(|_| Err("direct output thread failed".into()));
                if result.is_err() {
                    stopped.store(true, Ordering::Release);
                }
                result
            }) {
                Ok(handle) => threads.push(handle),
                Err(error) => {
                    stopped.store(true, Ordering::Release);
                    result = Err(error.to_string());
                    break;
                }
            }
        }
        for handle in threads {
            result = result.and(
                handle
                    .join()
                    .unwrap_or_else(|_| Err("direct output thread failed".into())),
            );
        }
        result
    })
}

impl Pending {
    pub(in crate::engine) fn extract(
        mut self,
        entries: &[Entry],
        dest: &Path,
        destination: Destination,
        opts: &EngineOptions,
        guards: &mut CheckedDirectories,
        ctl: &JobControl,
    ) -> Result<usize, String> {
        let _timer = PhaseTimer::new("direct-extract");
        let setup = PhaseTimer::new("direct-prepare-decode");
        let policy = crate::machine_policy::scope();
        let selection = Selection::new(&opts.selected);
        let staging = matches!(destination, Destination::Stage(_));
        let chosen = match &destination {
            Destination::Stage(mask) if mask.len() == entries.len() && (!opts.selected.is_empty() || !self.conflicts.is_empty()) => {
                for (entry, wanted) in entries.iter().zip(mask) {
                    if *wanted && !selection.contains_entry(entry) {
                        return Err("invalid stage selection".into());
                    }
                }
                mask.clone()
            }
            Destination::Stage(_) => return Err("invalid stage mask".into()),
            _ => entries.iter().map(|e| selection.contains_entry(e)).collect(),
        };
        if self.selected_only && (!staging || chosen.iter().all(|v| !*v)
            || entries.iter().any(|e| e.encrypted)
            || entries.iter().zip(&chosen).any(|(e, yes)| *yes && !e.is_dir && e.crc.is_empty())) {
            return Err("只能单独提取有校验值的未加密 ZIP 条目".into());
        }
        let completion_count = if self.selected_only { chosen.iter().filter(|v| **v).count() } else { entries.len() };
        if !staging && !chosen.iter().any(|wanted| *wanted) {
            return Err("selected archive entries were not found".into());
        }
        let file_count = entries
            .iter()
            .zip(&chosen)
            .filter(|(e, wanted)| !e.is_dir && **wanted)
            .count();
        let (total, selected) =
            entries
                .iter()
                .zip(&chosen)
                .fold((0u64, 0u64), |(total, selected), (entry, wanted)| {
                    (
                        total + entry.size,
                        selected + if *wanted { entry.size } else { 0 },
                    )
                });
        let journal = PublicationJournal::default();
        let public = opts.password.is_none() && entries.iter().all(|entry| !entry.encrypted);
        let ordinary = public && opts.selected.is_empty() && !staging;
        let workers = thread::available_parallelism()
            .map_or(1, |n| n.get())
            .min(10)
            .min(opts.threads.unwrap_or(u32::MAX).max(1) as usize);
        let inline = if ordinary && self.batch_capable {
            batch_plan(entries.iter().map(|e| (!e.is_dir).then_some(e.size)))
        } else { Vec::new() };
        let batching = !inline.is_empty();
        if PhaseTimer::enabled() {
            eprintln!("OA_DIRECT_WRITERS limit={workers} batch={batching} parallel={}", self.parallel);
        }
        let overlap = self.mode == 2
            && !batching
            && ordinary
            && file_count >= 128
            && matches!(&destination, Destination::Claim(_));
        let mut active = HashMap::new();
        let mut lanes = 1;
        let mut completed = None;
        let released = AtomicUsize::new(0);
        let result = (|| -> Result<usize, String> {
            ctl.check()?;
            policy.validate_output()?;
            if !staging {
                guards.selected_output_root = Some(dest.to_owned());
            }
            if let Destination::Claim(root) = &destination {
                let path = root.parent().ok_or("missing output parent")?;
                guards.allow_publication(path)?;
                let parent = checked_parent(path, guards)?;
                let leaf = root.file_name().ok_or("missing destination leaf")?;
                let file = crate::private_stage::create_journal_directory(&parent, leaf)?;
                let proof = created_directories::Identity::owned(&file)?;
                guards.exclusive_claim = true;
                guards.record_created_output_dir(root, &file, proof)?;
                guards.selected_output_root = Some(root.clone());
                guards.create_dirs(dest)?;
            }
            let mut ack = self.nonce.to_vec();
            ack.extend_from_slice(&(entries.len() as u32).to_le_bytes());
            for wanted in &chosen {
                ack.push(u8::from(*wanted));
                ack.extend_from_slice(&0u64.to_le_bytes());
            }
            if batching {
                ack.extend_from_slice(&SMALL_LIMIT.to_le_bytes());
                ack.extend_from_slice(&inline);
            }
            self.session.send(3, ack, ctl)?;
            let mut writer = worker_ack::AckWriter::new(&self.session)?;
            let mut parents = Parents::default();
            let mut verified_files = vec![false; entries.len()];
            let mut count = 0usize;
            let mut written = 0u64;
            let mut decoded = 0u64;
            let mut receipt = None;
            ctl.report_decoding("", count, file_count, decoded, total);
            drop(setup);
            let decode = PhaseTimer::new("direct-decode-and-publish");
            while let Some((kind, body)) = self.session.next(ctl)? {
                let mut data = Fields(&body);
                if data.take(16)? != self.nonce || receipt.is_some() {
                    return Err("invalid direct extraction response".into());
                }
                match kind {
                    31 if self.parallel
                        && public
                        && (ordinary || (self.mode == 2 && staging))
                        && lanes == 1
                        && count == 0
                        && active.is_empty()
                        && completed.is_none() =>
                    {
                        lanes = data.u32()? as usize;
                        data.end()?;
                        if !(2..=16).contains(&lanes) {
                            return Err("invalid direct decoder count".into());
                        }
                        if PhaseTimer::enabled() {
                            eprintln!("OA_DIRECT_LANES {lanes}");
                        }
                    }
                    30 if batching => {
                        let _timer = PhaseTimer::new("direct-batch");
                        let batch = parse_batch(data, entries, &mut verified_files, &inline)?;
                        let mut jobs = Vec::with_capacity(batch.len());
                        for (index, data) in batch {
                            ctl.check()?;
                            let entry = &entries[index];
                            let (target, parent) =
                                output_target(entry, dest, &mut parents, guards)?;
                            jobs.push(InlineOutput {
                                entry,
                                data,
                                target,
                                parent,
                            });
                        }
                        policy.validate_output()?;
                        publish_batch(
                            &jobs,
                            ctl,
                            &journal,
                            &released,
                            opts.zone_identifier.as_ref(),
                            workers,
                        )?;
                        count += jobs.len();
                        written += jobs.iter().map(|job| job.entry.size).sum::<u64>();
                        decoded = decoded.max(written);
                        ctl.report_decoding(
                            &jobs.last().unwrap().entry.name,
                            count,
                            file_count,
                            decoded,
                            total,
                        );
                    }
                    27 if active.len() < lanes => {
                        let _timer = PhaseTimer::new("direct-open-output");
                        let index = data.u32()? as usize;
                        data.end()?;
                        let entry = entries.get(index).ok_or("invalid direct output index")?;
                        if entry.is_dir
                            || !chosen[index]
                            || inline.get(index) == Some(&1)
                            || active.contains_key(&index)
                            || verified_files[index]
                            || completed
                                .as_ref()
                                .is_some_and(|(prior, _, _)| *prior == index)
                        {
                            return Err("unexpected direct output request".into());
                        }
                        let (target, output) = if staging {
                            let target = dest.join(validate_name(&entry.name)?);
                            let output = create_staged_output(&target, guards)?;
                            (target, Output::Stage(output))
                        } else {
                            let (target, parent) = output_target(entry, dest, &mut parents, guards)?;
                            let output = open_output(&target, &parent)?;
                            (target, Output::Public(output))
                        };
                        let handle = duplicate(
                            &self.session.child,
                            output.file().as_raw_handle(),
                            0x100082,
                        )?;
                        active.insert(index, (target, output));
                        let mut reply = self.nonce.to_vec();
                        reply.extend_from_slice(&(index as u32).to_le_bytes());
                        reply.extend_from_slice(&handle.to_le_bytes());
                        writer.send(28, reply, ctl)?;
                    }
                    29 => {
                        let index = data.u32()? as usize;
                        data.end()?;
                        if completed.is_some() {
                            return Err("direct output completion index mismatch".into());
                        }
                        let (target, output) = active
                            .remove(&index)
                            .ok_or("unexpected direct output completion")?;
                        completed = Some((index, target, output));
                        if overlap && lanes == 1 {
                            continue;
                        }
                    }
                    4 => {
                        let current = data.u64()?;
                        if data.u64()? != total || current > total {
                            return Err("invalid direct extraction progress".into());
                        }
                        data.end()?;
                        if current > decoded {
                            decoded = current;
                            ctl.report_decoding("", count, file_count, decoded, total);
                        }
                    }
                    5 => receipt = Some(terminal(data)?),
                    _ => return Err("unexpected direct extraction frame".into()),
                }
                // The worker can decode into the next capability after its
                // ACK while the verified previous file is finalized. Parallel
                // decoders already overlap and can finish in any order.
                if let Some((index, target, output)) = completed.take() {
                    let _timer = PhaseTimer::new("direct-commit-output");
                    let entry = &entries[index];
                    ctl.check()?;
                    if count % 256 == 0 {
                        policy.validate_output()?;
                    }
                    match output {
                        Output::Public(mut file) => {
                            finish_output(&mut file, entry, opts.zone_identifier.as_ref())?;
                            ctl.check()?;
                            drop(file.commit_owned(&target, &journal)?);
                            confirm_encrypted_output(entry, opts.extraction_password_use.as_deref());
                            if journal.retain_latest(ROLLBACK_FILES) {
                                released.fetch_add(1, Ordering::Relaxed);
                            }
                        }
                        Output::Stage(file) => {
                            if file.metadata().map_err(|e| e.to_string())?.len() != entry.size {
                                return Err(format!("decoded size differs for {}", entry.name));
                            }
                        }
                    }
                    verified_files[index] = true;
                    count += 1;
                    written += entry.size;
                    decoded = decoded.max(written);
                    if count == 1 || count % 64 == 0 || count == file_count {
                        ctl.report_decoding(&entry.name, count, file_count, decoded, total);
                    }
                }
            }
            drop(decode);
            let exit = {
                let _timer = PhaseTimer::new("direct-worker-exit");
                self.session.wait_exit(ctl)?
            };
            let _finalize = PhaseTimer::new("direct-finalize");
            let receipt =
                receipt.ok_or("direct extraction worker exited without verification receipt")?;
            if exit != 0
                || receipt.result != 0
                || receipt.outcome != 2
                || receipt.count != entries.len()
                || receipt.completed != completion_count
                || receipt.errors != [0, 0]
                || receipt.open != 0
                || receipt.decoded != if self.selected_only { selected } else { total }
                || receipt.written != selected
                || receipt.code != -1
                || count != file_count
                || !active.is_empty()
                || completed.is_some()
            {
                if receipt.code == 9
                    || (opts.password.is_some()
                        && entries.iter().any(|entry| entry.encrypted)
                        && (matches!(receipt.code, 2 | 3)
                            || (receipt.code == -1
                                && receipt.reason
                                    == "sticky source callback failure or cancellation")))
                {
                    return Err("incorrect password or damaged encrypted archive".into());
                }
                if receipt.code == 3 {
                    return Err("archive CRC verification failed".into());
                }
                return Err(format!(
                    "direct extraction worker failed ({:#010x}): {}",
                    receipt.result, receipt.reason
                ));
            }
            ctl.check()?;
            policy.validate_output()?;
            if self.selected_only && PhaseTimer::enabled() {
                eprintln!("OA_ZIP_ITEMS reused={} salvaged={} verified={} decoded={}", !opts.zip_salvage, opts.zip_salvage, completion_count, receipt.decoded);
            }
            // Empty directories and folder timestamps are finalized only after
            // the decoder confirms success for the complete archive.
            let mut directories = entries
                .iter()
                .zip(&chosen)
                .filter(|(e, yes)| e.is_dir && **yes)
                .map(|(entry, _)| Ok((dest.join(validate_name(&entry.name)?), entry)))
                .collect::<Result<Vec<_>, String>>()?;
            for (path, _) in &directories {
                ctl.check()?;
                // Restore below rechecks every component of a pinned path.
                if !guards.pinned(path) {
                    guards.create_dirs(path)?;
                }
            }
            if staging {
                // Metadata, conflict decisions and password receipts belong to
                // publication, after the private tree passes its own validation.
                return Ok(count);
            }
            directories.sort_by_key(|(path, _)| std::cmp::Reverse(path.components().count()));
            for (path, entry) in directories {
                ctl.check()?;
                guards.restore_created_directory_metadata(&path, entry)?;
            }
            policy.validate_output()?;
            ctl.check()?;
            guards.created_output_dirs.clear();
            Ok(count)
        })();
        let mode = self.mode;
        if mode == 2 && PhaseTimer::enabled() {
            let mut io = WorkerIoCounters::default();
            if unsafe { GetProcessIoCounters(self.session.child.as_raw_handle(), &mut io) } != 0 {
                eprintln!("OA_DIRECT_ZIP_READ_OPERATIONS {}", io.read_operations);
            }
        }
        drop(self); // Reap the decoder before abandoning the last writable handle or rolling back.
        drop(active);
        drop(completed);
        let released = released.into_inner();
        match result {
            Ok(count) => {
                // Only after all metadata, final policy and cancellation
                // checks have passed can the last rollback handles be closed.
                let _release = PhaseTimer::new("direct-release-journal");
                let mut files = journal
                    .files
                    .into_inner()
                    .unwrap_or_else(|e| e.into_inner());
                if batching && files.len() >= 256 {
                    thread::scope(|scope| {
                        let chunk = files.len().div_ceil(workers);
                        while files.len() > chunk {
                            let tail = files.split_off(files.len() - chunk);
                            // Spawn failure drops the unstarted closure (and
                            // its handles) here. No commit work remains.
                            let _ = thread::Builder::new().spawn_scoped(scope, move || drop(tail));
                        }
                        drop(files);
                    });
                } else {
                    drop(files);
                }
                drop(_release);
                if PhaseTimer::enabled() {
                    eprintln!("OA_DIRECT_EXTRACT files={count} mode={mode}");
                }
                if !staging {
                    ctl.set("complete", Some(100), "Extraction complete");
                }
                Ok(count)
            }
            Err(mut reason) => {
                let errors = journal.rollback();
                if !staging && (released != 0 || !errors.is_empty()) {
                    ctl.report_partial(dest, released, !errors.is_empty());
                }
                if ctl.check().is_err() && (released != 0 || !errors.is_empty()) {
                    reason = "任务已取消".into();
                }
                if released != 0 {
                    reason.push_str(&format!(
                        "。已保留 {released} 个解压完成并通过完整性检查的文件，位置：{}",
                        dest.display()
                    ));
                }
                if !errors.is_empty() {
                    reason.push_str(&format!(
                        "。另有 {} 个文件无法安全清理，请检查：{}",
                        errors.len(),
                        dest.display()
                    ));
                    for error in errors.iter().take(3) {
                        reason.push_str(&format!("。{error}"));
                    }
                }
                Err(reason)
            }
        }
    }
}
