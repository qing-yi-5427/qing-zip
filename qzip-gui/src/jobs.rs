use qzip_core::{engine::{JobControl, Progress}, operations::{self, OperationResponse, Request}};
use qzip_core::engine::REPAIR_PUBLISHING;
use serde::Serialize;
use serde_json::Value;
use std::{collections::BTreeMap, sync::{Arc, Mutex, OnceLock, atomic::{AtomicU64, Ordering}}};
use std::{io::{Read, Seek, SeekFrom}, fs::File, process::{Command, Stdio}, time::{Duration, Instant}};

mod completion;
mod idle;
pub(crate) use idle::wait_idle;
mod recycle;
mod recycle_probe;
use recycle_probe::validate_archive_header;
#[cfg(test)]
pub(crate) mod recycle_formats;
#[cfg(test)]
mod retention;
mod slots;
use slots::Slot;
struct Job { slot: Slot, control: JobControl, state: Mutex<JobState>, finished: std::sync::Condvar, matched_id: Option<String> }
struct JobState { status: String, result: Option<Arc<OperationResponse>>, error: Option<String> }
#[derive(Serialize)]
pub struct Snapshot {
    pub id: u64,
    pub status: String,
    pub progress: Progress,
    pub result: Option<Arc<OperationResponse>>,
    pub error: Option<String>,
}
impl Snapshot {
    pub fn completed(&self) -> bool { self.status == "complete" }
}
static JOBS: OnceLock<Mutex<BTreeMap<u64, Arc<Job>>>> = OnceLock::new();
static NEXT: AtomicU64 = AtomicU64::new(1);
const MAX_TRACKED_JOBS: usize = 12;
fn registry() -> &'static Mutex<BTreeMap<u64, Arc<Job>>> { JOBS.get_or_init(Default::default) }

// Integration tests share the real two-slot registry. Hold this across the
// entire test (including worker completion), not inside start_operation: the
// drag test intentionally runs two jobs together to verify isolated cancellation.
#[cfg(test)]
pub(crate) fn test_registry_guard() -> std::sync::MutexGuard<'static, ()> {
    static TEST_REGISTRY: Mutex<()> = Mutex::new(());
    TEST_REGISTRY.lock().unwrap()
}

fn has_running(jobs: &BTreeMap<u64, Arc<Job>>) -> bool {
    jobs.values().any(|job| {
        job.state
            .lock()
            .map(|state| state.status == "running")
            .unwrap_or(true)
    })
}
pub fn running() -> bool {
    registry().lock().map(|jobs| has_running(&jobs)).unwrap_or(true)
}
// Keep job admission and the nested-session close check in the same order.
pub(crate) fn if_idle<T>(close: impl FnOnce() -> T) -> Option<T> {
    let jobs = registry().lock().ok()?;
    (!has_running(&jobs)).then(close)
}
// Commit admission checks the cancellation flag under this same lock.
// Keep the acknowledgement and flag update indivisible for both entry points.
fn try_cancel_worker(control: &JobControl) -> Result<(), String> {
    let phase = control.progress.lock().unwrap_or_else(|e| e.into_inner());
    match phase.phase.as_str() {
        "recycling" => return Err("原包正在移入回收站，此阶段不可取消".into()),
        REPAIR_PUBLISHING => return Err("修复副本正在保存，原包保持不变。此阶段不可取消。".into()),
        _ => control.cancel(),
    }
    drop(phase);
    Ok(())
}

pub fn cancel_all() { if let Ok(jobs)=registry().lock(){for job in jobs.values(){
    let _ = try_cancel_worker(&job.control);
}} crate::verification::revoke(); }

fn check_cancel(control: &JobControl) -> Result<(), String> {
    if control.cancelled.load(Ordering::SeqCst) {Err("operation cancelled".into())} else {Ok(())}
}
fn validate_recycle_request(request: &Request) -> Result<(), String> {
    if request.operation != "extract" || request.require_selection || !request.options.selected.is_empty()
        || request.options.overwrite == "skip" {
        return Err("自动回收仅支持全部文件成功解压，不能使用选定范围或跳过策略".into());
    }
    Ok(())
}
fn capture_prefix(mut reader: impl Read, maximum: usize) -> Vec<u8> {
    let mut result=Vec::new(); let mut buffer=[0u8;8192];
    loop {match reader.read(&mut buffer) {Ok(0)|Err(_)=>break,Ok(n)=>{
        let keep=n.min(maximum.saturating_sub(result.len()));result.extend_from_slice(&buffer[..keep]);
    }}}
    result
}
/// Identical source proof for a normal whole-archive extraction and every
/// published deep/quick root. Never retry a failed ZIP/7z structural check
/// using the more permissive engine autodetection used for browsing.
pub(crate) fn verified_volume(
    source: &File, request: &Request, control: &JobControl,
) -> Result<Option<usize>, String> {
    check_cancel(control)?;
    if let Some(entries) = pinned_zip_entries(source)? {
        return Ok(Some(entries));
    }
    if !qzip_core::engine::standalone_7z_source(source)? {
        confirm_single_volume(source, request, control)?;
    }
    Ok(None)
}

fn confirm_single_volume(source: &File, request: &Request, control: &JobControl) -> Result<(), String> {
    let _policy = qzip_core::machine_policy::scope();
    use std::os::windows::process::CommandExt;
    check_cancel(control)?;
    let expected = recycle_probe::identify(source, std::path::Path::new(&request.path), control)?;
    if let Some(password)=&request.options.password {qzip_core::engine_password::validate(password)?;}
    let mut command=Command::new(qzip_core::engine::executable()?);
    command.args(["l","-slt","-sccUTF-8","-y","-spd"]).creation_flags(0x08000000)
        .stdin(if request.options.password.is_some(){Stdio::piped()}else{Stdio::null()})
        .stdout(Stdio::piped()).stderr(Stdio::piped());
    if let Some(cp)=request.options.codepage {command.arg(format!("-mcp={cp}"));}
    let mut child=qzip_core::engine::spawn_archive_process(command.arg("--").arg(&request.path)).map_err(|e|e.to_string())?;
    let password_input=match request.options.password.as_deref() {
        Some(password)=>match qzip_core::engine_password::PasswordInput::spawn(&mut child,password) {
            Ok(input)=>Some(input),
            Err(error)=>{let _=child.kill();let _=child.wait();return Err(error);}
        },
        None=>None,
    };
    let stdout=child.stdout.take().ok_or("无法读取归档信息")?;
    let stderr=child.stderr.take().ok_or("无法读取引擎状态")?;
    let out=std::thread::spawn(move||capture_prefix(stdout,65536));
    let err=std::thread::spawn(move||capture_prefix(stderr,4096));
    let start=Instant::now();
    let status=loop {
        if control.cancelled.load(Ordering::SeqCst) || start.elapsed()>Duration::from_secs(60) {
            let _=child.kill();let _=child.wait();let _=out.join();let _=err.join();
            if let Some(input)=password_input {let _=input.finish();}
            check_cancel(control)?;
            return Err("确认单卷状态超时，原压缩包保持不变".into());
        }
        match child.try_wait() {
            Ok(Some(status))=>break status,
            Ok(None)=>if let Err(e)=qzip_core::engine::wait_for_process(&child,Duration::from_millis(40)) {
                let _=child.kill();let _=child.wait();let _=out.join();let _=err.join();
                if let Some(input)=password_input {let _=input.finish();}
                return Err(e.to_string());
            },
            Err(e)=>{let _=child.kill();let _=child.wait();let _=out.join();let _=err.join();
                if let Some(input)=password_input {let _=input.finish();}
                return Err(e.to_string());}
        }
    };
    if let Some(input)=password_input {input.finish()?;}
    let bytes=out.join().map_err(|_|"归档信息读取失败")?;let _=err.join();
    if !status.success(){return Err("引擎未能确认完整的单卷压缩包，原包已保留。".into());}
    let text=String::from_utf8_lossy(&bytes);
    let (header,_)=text.split_once("\n----------").ok_or("归档信息不完整，不能自动回收")?;
    let detected = validate_archive_header(header, source.metadata().map_err(|e| e.to_string())?.len())?;
    if detected != expected {
        return Err("文件头与引擎识别的压缩格式不一致，已保留原包。".into());
    }
    check_cancel(control)
}

pub(crate) struct PinnedZipDirectory {
    pub entries: usize,
    pub bytes: u64,
}

pub(crate) fn pinned_zip_entries(file: &File) -> Result<Option<usize>, String> {
    pinned_zip_directory(file).map(|directory| directory.map(|layout| layout.entries))
}

// Read the end record from the same pinned file held through publication.
pub(crate) fn pinned_zip_directory(mut file: &File) -> Result<Option<PinnedZipDirectory>, String> {
    let mut signature = [0; 4];
    file.seek(SeekFrom::Start(0)).and_then(|_| file.read_exact(&mut signature))
        .map_err(|e| if e.kind() == std::io::ErrorKind::UnexpectedEof {
            "文件过短，无法确认压缩包格式。".to_string()
        } else { e.to_string() })?;
    if !matches!(&signature, b"PK\x03\x04" | b"PK\x05\x06") {
        return Ok(None);
    }
    let length = file.metadata().map_err(|e| e.to_string())?.len();
    // Include the ZIP64 locator even with a maximum-length classic comment.
    let tail_length = length.min(65_577);
    file.seek(SeekFrom::End(-(tail_length as i64))).map_err(|e| e.to_string())?;
    let mut bytes = vec![0; tail_length as usize];
    file.read_exact(&mut bytes).map_err(|e| e.to_string())?;
    let invalid = || "ZIP 单卷结束记录无效，原压缩包已保留".to_owned();
    let u16_at = |bytes: &[u8], offset| u16::from_le_bytes(bytes[offset..offset+2].try_into().unwrap());
    let u32_at = |bytes: &[u8], offset| u32::from_le_bytes(bytes[offset..offset+4].try_into().unwrap());
    let u64_at = |bytes: &[u8], offset| u64::from_le_bytes(bytes[offset..offset+8].try_into().unwrap());
    let mut ends = bytes.windows(22).enumerate().rev().filter_map(|(position, record)| {
        (record.starts_with(b"PK\x05\x06")
            && position + 22 + usize::from(u16_at(record, 20)) == bytes.len())
            .then_some(position)
    });
    let pos = ends.next().ok_or_else(invalid)?;
    if ends.next().is_some() {
        return Err(invalid());
    }
    let classic = &bytes[pos..];
    let count = u16_at(classic, 10);
    if u16_at(classic, 4) != 0 || u16_at(classic, 6) != 0 || u16_at(classic, 8) != count {
        return Err(invalid());
    }
    let classic_offset = length - tail_length + pos as u64;
    let size = u32_at(classic, 12);
    let offset = u32_at(classic, 16);
    if pos >= 20 && bytes[pos-20..pos].starts_with(b"PK\x06\x07") {
        let locator = &bytes[pos-20..pos];
        let record_offset = u64_at(locator, 8);
        let locator_offset = classic_offset.checked_sub(20).ok_or_else(invalid)?;
        if u32_at(locator, 4) != 0 || u32_at(locator, 16) != 1
            || record_offset.checked_add(56).is_none_or(|end| end > locator_offset)
        {
            return Err(invalid());
        }
        let mut record = [0; 56];
        file.seek(SeekFrom::Start(record_offset)).and_then(|_| file.read_exact(&mut record))
            .map_err(|e| e.to_string())?;
        let total = u64_at(&record, 32);
        let zip64_size = u64_at(&record, 40);
        let zip64_offset = u64_at(&record, 48);
        if !record.starts_with(b"PK\x06\x06")
            || u64_at(&record, 4) < 44
            || record_offset.checked_add(12).and_then(|start| start.checked_add(u64_at(&record, 4))) != Some(locator_offset)
            || u32_at(&record, 16) != 0 || u32_at(&record, 20) != 0
            || u64_at(&record, 24) != total
            || zip64_offset.checked_add(zip64_size) != Some(record_offset)
            || (count != u16::MAX && u64::from(count) != total)
            || (size != u32::MAX && u64::from(size) != zip64_size)
            || (offset != u32::MAX && u64::from(offset) != zip64_offset)
        {
            return Err(invalid());
        }
        let entries = usize::try_from(total).map_err(|_| invalid())?;
        return Ok(Some(PinnedZipDirectory { entries, bytes: zip64_size }));
    }
    if count == u16::MAX || u64::from(offset) + u64::from(size) != classic_offset {
        return Err(invalid());
    }
    Ok(Some(PinnedZipDirectory { entries: usize::from(count), bytes: u64::from(size) }))
}
pub(crate) fn commit_recycle(control: &JobControl) -> Result<(), String> {
    let mut phase=control.progress.lock().unwrap_or_else(|e|e.into_inner());
    check_cancel(control)?;
    *phase=Progress{phase:"recycling".into(),percent:None,message:"解压已完成，正在将原压缩包移入回收站（此阶段不可取消）".into(),..Progress::default()};
    Ok(())
}
fn verify_completed_files(result: &Value, expected: u64, control: &JobControl) -> Result<(),String> {
    check_cancel(control)?;
    if expected == 0 || result.get("files").and_then(Value::as_u64)!=Some(expected) {
        return Err("实际解压文件数不匹配，原压缩包保持不变".into());
    }
    Ok(())
}
enum Review {
    Deep(crate::deep_extract::ReviewedSources),
    Save(Arc<crate::nested::WritebackReview>),
}

fn execute_job(mut request: Request, recycle_after: bool, control: &JobControl,
    review: Option<Review>, written_parents: &mut Vec<String>) -> Result<OperationResponse,String> {
    if request.operation == "list" { request.capture_revision = true; }
    if let Some(id)=request.password_id.take() {
        if request.options.password.is_some(){return Err("choose password or password_id, not both".into());}
        request.options.password=Some(qzip_core::services::Vault::open(operations::vault_path()?)?.password_book_password(&id)?);
    }
    if request.operation == "external-edit" {return crate::nested::edit_job(request.path,request.name,request.options,request.label);}
    if matches!(request.operation.as_str(), "deep-extract" | "deep-resume" | "deep-discard") {
        let sources = match review {
            Some(Review::Deep(sources)) => Some(sources),
            None => None,
            _ => return Err("请重新核对深度解压范围。".into()),
        };
        return crate::deep_extract::execute(request, recycle_after, control, sources);
    }
    if matches!(request.operation.as_str(), "nested-save" | "external-save") {
        let review = match review {
            Some(Review::Save(review)) => Some(review),
            None => None,
            _ => return Err("请重新核对写回范围。".into()),
        };
        return crate::nested::save_recording(
            &request.path, control, request.operation == "external-save", review.as_deref(), written_parents,
        );
    }
    if request.operation == "nested-open" { return crate::nested::open_job(request.path,request.name,request.options); }
    crate::nested::validate_request(&request, recycle_after)?;
    let _repair_read = crate::nested::hold_repair(&request)?;
    let edit_path = request.path.clone();
    let receipt = crate::nested::track(&mut request)?;
    let password_use = request.options.extraction_password_use.clone()
        .and_then(|evidence| request.options.password.clone().map(|password| (evidence, password)));
    let mut result = execute_archive_job(request, recycle_after, control);
    if let (Some((evidence, password)), Ok(OperationResponse::Json(output))) = (password_use, &mut result) {
        let published = output.get("files").and_then(Value::as_u64).unwrap_or(0) as usize;
        if !control.cancelled.load(Ordering::SeqCst) && evidence.verified(published) {
            if let Err(error) = crate::password_book::remember([(edit_path.as_str(), password.as_str())]) {
                output["password_book_error"] = Value::String(error);
            }
        }
    }
    if let Some(revision) = receipt.and_then(|r|r.take()) {
        if let Some(warning) = crate::nested::committed(&edit_path, &revision) {
            if let Ok(OperationResponse::Json(output)) = &mut result {
                output["recovery_warning"] = Value::String(warning);
            }
        }
    }
    result
}

fn execute_archive_job(request: Request, recycle_after: bool, control: &JobControl) -> Result<OperationResponse,String> {
    execute_archive_job_with_recycler(request, recycle_after, control, |guard| {
        guard.recycle(|| commit_recycle(control))
    })
}
fn execute_archive_job_with_recycler(
    mut request: Request, recycle_after: bool, control: &JobControl,
    recycle_source: impl FnOnce(crate::desktop::ArchiveRecycleGuard) -> Result<(), String>,
) -> Result<OperationResponse,String> {
    if !recycle_after {return operations::execute_request(request);}
    check_cancel(control)?;
    if request.operation != "extract" {
        return operations::execute_request(request);
    }
    let inventory = Arc::new(OnceLock::new());
    request.options.extraction_inventory = Some(inventory.clone());
    let proof = (|| {
        validate_recycle_request(&request)?;
        let guard = crate::desktop::ArchiveRecycleGuard::acquire(&request.path)?;
        let zip_entries = verified_volume(guard.file(), &request, control)?;
        Ok::<_, String>((guard, zip_entries))
    })();
    check_cancel(control)?;
    let mut result = operations::execute(request)?;
    recycle::finish(&mut result, inventory.get(), proof, control, |guard| {
        let _admission = crate::nested::recycle_admission([guard.path()])?;
        recycle_source(guard)
    });
    Ok(OperationResponse::Json(result))
}

#[cfg(test)]
pub fn start_operation(request: Request, recycle_after: Option<bool>) -> Result<u64, String> {
    start_controlled(request, recycle_after.unwrap_or(false), JobControl::new(), |_| {})
}

pub(crate) fn start_desktop_operation(request: Request, recycle_after: bool) -> Result<u64, String> {
    start_worker(request, recycle_after, None, JobControl::new(), |_| {})
}

pub(crate) fn start_reviewed_deep_operation(
    request: Request,
    reviewed: crate::deep_extract::ReviewedSources,
) -> Result<u64, String> {
    start_worker(request, true, Some(Review::Deep(reviewed)), JobControl::new(), |_| {})
}

pub fn start_reviewed_writeback(
    request: Request,
    reviewed: Arc<crate::nested::WritebackReview>,
) -> Result<u64, String> {
    if !matches!(request.operation.as_str(), "nested-save" | "external-save") {
        return Err("请重新核对写回范围。".into());
    }
    start_worker(request, false, Some(Review::Save(reviewed)), JobControl::new(), |_| {})
}

pub(super) fn start_controlled(request: Request, recycle_after: bool, control: JobControl,
    finished: impl FnOnce(bool) + Send + 'static) -> Result<u64, String> {
    start_worker(request, recycle_after, None, control, finished)
}

fn start_worker(mut request: Request, recycle_after: bool,
    reviewed: Option<Review>, control: JobControl,
    finished: impl FnOnce(bool) + Send + 'static) -> Result<u64, String> {
    if request.operation == "recover" {
        return Err("不支持密码猜测。请使用已知的归档密码。".into());
    }
    let slot = Slot::for_request(&request);
    let mut jobs = registry().lock().map_err(|_|"job registry unavailable")?;
    slot.admit(jobs.values().filter(|j|j.state.lock().map(|s|s.status=="running").unwrap_or(true)).map(|j| &j.slot))?;
    // A completed job can still be between wait_operation(defer_listing)
    // and take_archive_listing. Only its owner can release the receipt.
    if jobs.len() >= MAX_TRACKED_JOBS {
        return Err("待接收的任务结果已满，请稍后重试。".into());
    }
    request.options.control=Some(control.clone());
    let verification=crate::verification::prepare(&mut request,recycle_after);
    let job=Arc::new(Job::new(slot, control, request.password_id.clone()));
    let id=NEXT.fetch_add(1,Ordering::Relaxed); jobs.insert(id,job.clone());
    let worker = std::thread::Builder::new().spawn(move || {
        let mut written_parents = Vec::new();
        let result = std::panic::catch_unwind(std::panic::AssertUnwindSafe(||execute_job(request,recycle_after,&job.control,reviewed,&mut written_parents)))
            .unwrap_or_else(|_|Err("归档任务异常结束".into()));
        job.finish(result, written_parents, verification, finished);
    });
    if let Err(error) = worker { jobs.remove(&id); return Err(error.to_string()); }
    Ok(id)
}

pub fn operation_status(id:u64)->Result<Snapshot,String>{
    let job=registry().lock().map_err(|_|"job registry unavailable")?.get(&id).cloned().ok_or("任务不存在或已释放")?;
    let state=job.state.lock().map_err(|_|"job state unavailable")?;
    Ok(Snapshot{id,status:state.status.clone(),progress:job.control.snapshot(),result:state.result.clone(),error:state.error.clone()})
}

fn wait_snapshot(job: &Job, id: u64, timeout: Duration) -> Result<Snapshot,String> {
    let state=job.state.lock().map_err(|_|"job state unavailable")?;
    // Predicate and notification share the state lock: completion before or
    // during registration is never lost. Timeout only refreshes progress.
    let (state,_)=job.finished.wait_timeout_while(state,timeout,|s|s.status=="running")
        .map_err(|_|"job state unavailable")?;
    Ok(Snapshot{id,status:state.status.clone(),progress:job.control.snapshot(),result:state.result.clone(),error:state.error.clone()})
}

pub fn wait_operation(id: u64, defer_listing: Option<bool>) -> Result<Snapshot, String> {
    let job=registry().lock().map_err(|_|"job registry unavailable")?.get(&id).cloned().ok_or("任务不存在或已释放")?;
    let mut snapshot = wait_snapshot(&job, id, Duration::from_millis(150))?;
    if defer_listing == Some(true)
        && matches!(snapshot.result.as_deref(), Some(OperationResponse::Listing { .. }))
    {
        snapshot.result = None;
    }
    Ok(snapshot)
}

/// The directory is moved from the completed worker without serializing or
/// copying its entries. Poll with defer_listing=true to avoid retaining a second
/// reference to the original response while taking the result.
#[derive(Debug, Clone)]
pub struct ArchiveListing {
    pub entries: Arc<Vec<qzip_core::engine::Entry>>,
    pub details: qzip_core::engine::browse::Details,
    pub archive_revision: Option<String>,
    pub header_encrypted: Option<bool>,
    pub multi_volume: bool,
    pub legacy_names: bool,
    pub matched_password_id: Option<String>,
}

pub fn take_archive_listing(id: u64) -> Result<ArchiveListing, String> {
    let job=registry().lock().map_err(|_|"job registry unavailable")?.get(&id).cloned().ok_or("任务不存在或已释放")?;
    let mut state = job.state.lock().map_err(|_| "job state unavailable")?;
    if !matches!(state.result.as_deref(), Some(OperationResponse::Listing { .. })) {
        return Err("压缩包目录尚未就绪或已经读取".into());
    }
    let result = Arc::try_unwrap(state.result.take().unwrap()).map_err(|shared| {
        state.result = Some(shared);
        "请先释放仍在使用的任务快照".to_string()
    })?;
    match result {
        OperationResponse::Listing { entries, details, header_encrypted, archive_revision, multi_volume, legacy_names } => {
            Ok(ArchiveListing { entries:Arc::new(entries), details, header_encrypted, archive_revision, multi_volume, legacy_names, matched_password_id:job.matched_id.clone() })
        }
        OperationResponse::Json(_) => unreachable!(),
    }
}

pub fn cancel_operation(id:u64)->Result<(),String>{
    let job=registry().lock().map_err(|_|"job registry unavailable")?.get(&id).cloned().ok_or("任务不存在")?;
    try_cancel_worker(&job.control)?;
    crate::verification::revoke_idle(); Ok(())
}

// Only startup speculation owns an unclaimed ID and may drop its registry
// entry before completion. The worker still holds its control and source pin.
pub(crate) fn discard_prepared_listing(id: u64) {
    let job = registry().lock().unwrap_or_else(|e| e.into_inner()).remove(&id);
    if let Some(job) = job {
        job.control.cancel();
    }
}

/// Release a terminal job after receiving its result, even on error or
/// cancellation. Forgetting an already released job is harmless.
pub fn forget_operation(id:u64)->Result<(),String>{
    let mut jobs=registry().lock().map_err(|_|"job registry unavailable")?;
    if let Some(job)=jobs.get(&id) {
        if job.state.lock().map_err(|_|"job state unavailable")?.status=="running" {return Err("运行中的任务不能释放".into());}
    }
    jobs.remove(&id);Ok(())
}

#[cfg(test)] mod tests {
    use super::*;
    #[test]
    fn repair_publication_rejects_late_cancel_without_setting_the_flag() {
        for (phase, accepted) in [("recovering", true), ("testing", true), (REPAIR_PUBLISHING, false)] {
            let control = JobControl::new();
            control.progress.lock().unwrap().phase = phase.to_owned();
            let result = try_cancel_worker(&control);
            assert_eq!(result.is_ok(), accepted);
            assert_eq!(control.cancelled.load(std::sync::atomic::Ordering::SeqCst), accepted);
            assert_eq!(control.snapshot().phase, phase);
        }
    }

    #[test]
    fn zip_creation_job_returns_the_new_archive_and_completed_progress() {
        let _registry = test_registry_guard();
        let temp = tempfile::tempdir().unwrap();
        let source = temp.path().join("source");
        std::fs::create_dir(&source).unwrap();
        std::fs::write(source.join("notes.txt"), b"desktop create").unwrap();
        for n in 0..2048 {
            std::fs::write(source.join(format!("entry-{n:04}.txt")), b"desktop source").unwrap();
        }
        let archive = temp.path().join("result.zip").display().to_string();
        let request = Request {
            operation: "create".into(), format: "zip".into(), path: archive.clone(),
            inputs: vec![source.display().to_string()], ..Default::default()
        };
        let id = start_operation(request, None).unwrap();
        let job = registry().lock().unwrap().get(&id).cloned().unwrap();
        let state = wait_snapshot(&job, id, Duration::from_secs(30)).unwrap();
        assert_eq!(state.status, "complete", "{:?}", state.error);
        assert_eq!(state.progress.percent, Some(100));
        assert_eq!(serde_json::to_value(&state).unwrap()["result"]["outputs"], serde_json::json!([archive]));
        let entry = qzip_core::engine::preview(&archive, "source/notes.txt", &Default::default()).unwrap();
        assert_eq!(entry,b"desktop create");
        forget_operation(id).unwrap();
    }
    #[test] fn real_local_link_job_uses_typed_request_and_returns_created_path(){
        let _registry=test_registry_guard();let root=tempfile::tempdir().unwrap();let source=root.path().join("source");std::fs::write(&source,b"keep").unwrap();
        let request:Request=serde_json::from_value(serde_json::json!({"operation":"fs-create-link","path":source,"dest":root.path(),"name":"link","link_kind":"hard","options":{"overwrite":"error"}})).unwrap();
        let id=start_operation(request,None).unwrap();let job=registry().lock().unwrap().get(&id).cloned().unwrap();
        let state=wait_snapshot(&job,id,Duration::from_secs(10)).unwrap();assert_eq!(state.status,"complete","{:?}",state.error);
        assert_eq!(serde_json::to_value(state.result).unwrap()["path"],root.path().join("link").display().to_string());
        assert_eq!(std::fs::read(source).unwrap(),b"keep");forget_operation(id).unwrap();
    }
    #[test] fn real_ads_export_jobs_preserve_partial_cancellation_details(){
        let _registry=test_registry_guard();let root=tempfile::tempdir().unwrap();let source=root.path().join("source");let dest=root.path().join("out");std::fs::write(&source,b"base untouched").unwrap();std::fs::create_dir(&dest).unwrap();
        std::fs::write(format!("{}:first",source.display()),b"first").unwrap();let large=File::create(format!("{}:large",source.display())).unwrap();large.set_len(256*1024*1024).unwrap();drop(large);
        let listed=qzip_core::operations::execute(serde_json::from_value(serde_json::json!({"operation":"fs-streams","path":source})).unwrap()).unwrap();
        let request:Request=serde_json::from_value(serde_json::json!({"operation":"fs-export-streams","path":source,"dest":dest,"stream_revision":listed["revision"],"stream_exports":[{"name":"first","size":5,"output_name":"first.txt"},{"name":"large","size":256*1024*1024,"output_name":"large.bin"}]})).unwrap();
        let control=JobControl::new();let observer=control.clone();let id=start_controlled(request,false,control,|_|{}).unwrap();let job=registry().lock().unwrap().get(&id).cloned().unwrap();
        let deadline=Instant::now()+Duration::from_secs(15);loop{let progress=observer.snapshot();if progress.message.contains("2 / 2"){observer.cancel();break;}assert!(Instant::now()<deadline,"second ADS never started");std::thread::sleep(Duration::from_millis(1));}
        let state=wait_snapshot(&job,id,Duration::from_secs(15)).unwrap();assert_eq!(state.status,"cancelled");let error=state.error.unwrap();assert!(error.contains("已导出 1 / 2"),"{error}");assert!(error.contains("first.txt"),"{error}");assert!(error.contains("operation cancelled"));
        assert_eq!(std::fs::read(dest.join("first.txt")).unwrap(),b"first");assert!(!dest.join("large.bin").exists());assert_eq!(std::fs::read_dir(&dest).unwrap().count(),1);assert_eq!(std::fs::read(&source).unwrap(),b"base untouched");forget_operation(id).unwrap();
    }
    #[test] fn real_existing_link_jobs_inspect_edit_and_clear_without_sync_bridge(){
        let _registry=test_registry_guard();let root=tempfile::tempdir().unwrap();let path=root.path().join("wsl-link");
        let run=|body:serde_json::Value|{
            let request:Request=serde_json::from_value(body).unwrap();let id=start_operation(request,None).unwrap();let job=registry().lock().unwrap().get(&id).cloned().unwrap();
            let state=wait_snapshot(&job,id,Duration::from_secs(10)).unwrap();assert_eq!(state.status,"complete","{:?}",state.error);let result=serde_json::to_value(state.result).unwrap();forget_operation(id).unwrap();result
        };
        run(serde_json::json!({"operation":"fs-create-link","dest":root.path(),"name":"wsl-link","link_kind":"wsl","wsl_target":"../old"}));
        let before=run(serde_json::json!({"operation":"fs-inspect-link","path":path}));assert_eq!(before["target"],"../old");assert!(before["receipt"]["file_id"].is_string());
        run(serde_json::json!({"operation":"fs-edit-link","path":path,"link_receipt":before["receipt"],"link_target":"/new/用户"}));
        let after=run(serde_json::json!({"operation":"fs-inspect-link","path":path}));assert_eq!(after["target"],"/new/用户");
        assert_eq!(run(serde_json::json!({"operation":"fs-clear-link-data","path":path,"link_receipt":after["receipt"]}))["removed"],true);
        assert!(std::fs::symlink_metadata(&path).unwrap().is_file());
    }
    #[test]
    fn native_listing_transfers_the_entry_buffer_once_and_keeps_revision() {
        let _registry = test_registry_guard();
        let root = tempfile::tempdir().unwrap();
        let archive = root.path().join("目录.zip");
        let input = root.path().join("说明.txt");
        std::fs::write(&input, b"native").unwrap();
        qzip_core::zipfmt::create_zip(archive.to_str().unwrap(), &[input.display().to_string()], true).unwrap();
        let id = crate::start_operation(Request {
            operation: "list".into(),
            path: archive.display().to_string(),
            ..Default::default()
        }, None, None, None).unwrap();
        let deadline = Instant::now() + Duration::from_secs(15);
        loop {
            let snapshot = wait_operation(id, Some(true)).unwrap();
            assert!(snapshot.result.is_none());
            if snapshot.status != "running" {
                assert_eq!(snapshot.status, "complete", "{:?}", snapshot.error);
                break;
            }
            assert!(Instant::now() < deadline);
        }
        let borrowed = operation_status(id).unwrap();
        let Some(OperationResponse::Listing { entries, .. }) = borrowed.result.as_deref() else {
            panic!("missing listing");
        };
        let initial = entries.as_ptr();
        assert!(take_archive_listing(id).is_err());
        drop(borrowed);
        let listing = take_archive_listing(id).unwrap();
        assert!(take_archive_listing(id).is_err());
        forget_operation(id).unwrap();
        assert_eq!(listing.entries.as_ptr(), initial);
        assert_eq!(listing.entries[0].name, "说明.txt");
        assert_eq!(listing.entries[0].size, 6);
        assert_eq!(listing.details.format, "zip");
        assert!(listing.archive_revision.is_some_and(|value| !value.is_empty()));
        assert!(!listing.multi_volume);
    }

    #[test]
    fn real_listing_job_serializes_the_shared_entries_in_each_snapshot() {
        let _registry = test_registry_guard();
        let root = tempfile::tempdir().unwrap();
        let archive = root.path().join("example.zip").display().to_string();
        let input = root.path().join("note.txt");
        std::fs::write(&input, b"contents").unwrap();
        qzip_core::engine::create(&archive, &[input.display().to_string()], "zip", &Default::default()).unwrap();
        let request = || Request { operation: "list".into(), path: archive.clone(), capture_revision:true, ..Default::default() };
        let expected = operations::execute_request(request()).unwrap();
        let expected_json = operations::execute(request()).unwrap();
        assert!(expected_json["archive_revision"].as_str().is_some_and(|s| !s.is_empty()));
        let id = start_operation(request(), None).unwrap();
        let job = registry().lock().unwrap().get(&id).cloned().unwrap();
        let first = wait_snapshot(&job, id, Duration::from_secs(30)).unwrap();
        assert_eq!(first.status, "complete", "{:?}", first.error);
        assert!(matches!(first.result.as_deref(), Some(OperationResponse::Listing { entries, .. }) if entries.len() == 1));
        let second = operation_status(id).unwrap();
        assert!(Arc::ptr_eq(first.result.as_ref().unwrap(), second.result.as_ref().unwrap()));
        forget_operation(id).unwrap();
        assert_eq!(serde_json::to_value(&first.result).unwrap(), expected_json);
        assert_eq!(serde_json::to_vec(&first.result).unwrap(), serde_json::to_vec(&expected).unwrap());
        assert_eq!(serde_json::to_vec(&second.result).unwrap(), serde_json::to_vec(&expected).unwrap());
    }
    #[test]
    fn smart_zip_job_keeps_selected_layout_and_full_output() {
        let _registry = test_registry_guard();
        let root = tempfile::tempdir().unwrap();
        let wrapped = root.path().join("bundle");
        std::fs::create_dir(&wrapped).unwrap();
        std::fs::write(wrapped.join("selected.txt"), b"first").unwrap();
        std::fs::write(wrapped.join("other.txt"), b"second").unwrap();
        let archive = root.path().join("bundle.zip").display().to_string();
        qzip_core::engine::create(&archive, &[wrapped.display().to_string()], "zip", &Default::default()).unwrap();
        for (name, selected, count) in [
            ("selected", vec!["bundle/selected.txt".to_owned()], 1),
            ("full", Vec::new(), 2),
        ] {
            let dest = root.path().join(name);
            let id = start_operation(Request {
                operation: "extract".into(),
                path: archive.clone(),
                dest: dest.display().to_string(),
                smart: true,
                options: qzip_core::engine::EngineOptions { selected, ..Default::default() },
                ..Default::default()
            }, None).unwrap();
            let job = registry().lock().unwrap().get(&id).cloned().unwrap();
            let snapshot = wait_snapshot(&job, id, Duration::from_secs(30)).unwrap();
            assert_eq!(snapshot.status, "complete", "{:?}", snapshot.error);
            let Some(OperationResponse::Json(result)) = snapshot.result.as_deref() else { panic!("missing extraction result") };
            assert_eq!(result["files"].as_u64(), Some(count));
            assert_eq!(result["destination"].as_str(), dest.to_str());
            assert_eq!(std::fs::read(dest.join("bundle").join("selected.txt")).unwrap(), b"first");
            assert_eq!(dest.join("bundle").join("other.txt").exists(), count == 2);
            forget_operation(id).unwrap();
        }
    }

    #[test]
    fn completion_wait_handles_finished_and_inflight_jobs_without_lost_wakeup() {
        let job=Arc::new(Job{slot:Slot::Other,control:JobControl::new(),state:Mutex::new(JobState{status:"running".into(),result:None,error:None}),finished:std::sync::Condvar::new(),matched_id:None});
        assert_eq!(wait_snapshot(&job,1,Duration::from_millis(1)).unwrap().status,"running");
        let worker=job.clone();
        let thread=std::thread::spawn(move||{
            std::thread::sleep(Duration::from_millis(20));
            let mut state=worker.state.lock().unwrap();state.status="complete".into();state.result=Some(Arc::new(OperationResponse::Json(serde_json::json!({"valid":true}))));
            worker.finished.notify_all();
        });
        let start=Instant::now();
        let state=wait_snapshot(&job,1,Duration::from_secs(5)).unwrap();
        assert_eq!(state.status,"complete");
        assert_eq!(serde_json::to_value(&state).unwrap()["result"],serde_json::json!({"valid":true}));
        assert!(start.elapsed()<Duration::from_secs(2));thread.join().unwrap();
        let start=Instant::now();
        let next=wait_snapshot(&job,1,Duration::from_secs(5)).unwrap();
        assert_eq!(next.status,"complete");
        assert!(Arc::ptr_eq(state.result.as_ref().unwrap(), next.result.as_ref().unwrap()));
        assert!(start.elapsed()<Duration::from_secs(2));
    }
    #[test] fn unknown_job_fails(){assert!(operation_status(u64::MAX).is_err());assert!(cancel_operation(u64::MAX).is_err());}
    #[test] fn background_failure_is_reported_and_released(){
        let _registry = test_registry_guard();
        let id=start_operation(Request{operation:"unknown".into(),..Default::default()},None).unwrap();
        for _ in 0..100 {let s=operation_status(id).unwrap();if s.status!="running"{assert_eq!(s.status,"failed");assert!(s.error.is_some());forget_operation(id).unwrap();return;}std::thread::sleep(std::time::Duration::from_millis(10));}
        panic!("job did not finish");
    }
    #[test] fn recycle_requires_complete_extraction_and_non_skip_policy() {
        let mut request=Request{operation:"extract".into(),..Default::default()};
        assert!(validate_recycle_request(&request).is_ok());
        request.options.selected.push("only-one.txt".into());
        assert!(validate_recycle_request(&request).is_err());
        request.options.selected.clear();
        request.require_selection = true;
        assert!(validate_recycle_request(&request).is_err());
        request.require_selection = false;
        request.options.overwrite="skip".into();
        assert!(validate_recycle_request(&request).is_err());
        request.options.overwrite="overwrite".into();request.operation="test".into();
        assert!(validate_recycle_request(&request).is_err());
    }
    #[test] fn recycle_checks_real_archive_header_instead_of_extension() {
        for header in ["Type = 7z\n", "Type = zip\n", "Type = gzip\nType = tar\n", "Type = xz\n"] {
            assert!(validate_archive_header(header, 80).is_ok());
        }
        for header in ["", "Type = Split\nType = 7z\n", "Type = Rar\n", "Type = zip\nVolumes = 2\n", "Type = zip\nMultivolume = +\n", "Type = zip\nVolumeIndex = 1\n"] {
            assert!(validate_archive_header(header, 80).is_err(),"{header}");
        }
        for kind in ["Rar", "Rar5"] {
            let header = format!("Type = {kind}\nPhysical Size = 80\nMultivolume = -\nVolumes = 1\n");
            assert!(validate_archive_header(&header, 80).is_ok());
            assert!(validate_archive_header(&header, 81).is_err());
            for field in ["Multivolume = -", "Volumes = 1", "Physical Size = 80"] {
                assert!(validate_archive_header(&header.replace(field, ""), 80).is_err());
            }
            assert!(validate_archive_header(&header.replace(" = -", " = +"), 80).is_err());
            assert!(validate_archive_header(&header.replace("Volumes = 1", "Volumes = 2"), 80).is_err());
        }
    }
    #[test] fn recycle_header_check_uses_password_stdin_and_keeps_split_safety() {
        use qzip_core::engine::{self,EngineOptions};
        let confirm_single_volume = |r: &Request, c: &JobControl| {
            super::confirm_single_volume(&File::open(&r.path).unwrap(), r, c)
        };
        let temp=tempfile::tempdir().unwrap();let root=temp.path();
        let input=root.join("input.txt");std::fs::write(&input,b"synthetic recycle header fixture").unwrap();
        let archive=root.join("encrypted.7z").display().to_string();
        let options=EngineOptions{password:Some(" header 中文 🔐 ".into()),..Default::default()};
        engine::create(&archive,&[input.display().to_string()],"7z",&options).unwrap();
        let mut request=Request{operation:"extract".into(),path:archive,options:options.clone(),..Default::default()};
        confirm_single_volume(&request,&JobControl::new()).unwrap();
        request.options.password=Some("wrong".into());
        assert!(confirm_single_volume(&request,&JobControl::new()).is_err());
        request.options.password=None;
        assert!(confirm_single_volume(&request,&JobControl::new()).is_err());
        let cancelled=JobControl::new();cancelled.cancel();
        assert_eq!(confirm_single_volume(&request,&cancelled).unwrap_err(),"operation cancelled");
        let split=root.join("split.7z").display().to_string();
        let split_options=EngineOptions{volume_bytes:Some(128),..options.clone()};
        let volumes=engine::create(&split,&[input.display().to_string()],"7z",&split_options).unwrap();
        request.path=volumes[0].clone();request.options=options;
        assert!(confirm_single_volume(&request,&JobControl::new()).is_err());
    }
    #[test] fn recycle_credits_only_complete_proven_outputs() {
        use qzip_core::engine::{self, EngineOptions};
        let temp = tempfile::tempdir().unwrap();
        let root = temp.path();
        let input = root.join("member.txt");
        std::fs::write(&input, b"recycle completion test").unwrap();
        let path = root.join("archive.zip").display().to_string();
        engine::create(&path, &[input.display().to_string()], "zip", &EngineOptions::default()).unwrap();
        let original = std::fs::read(&path).unwrap();
        let run = |destination: &str, selected: Vec<String>, overwrite: &str, expected_recycle| {
            let control = JobControl::new();
            let request = Request {
                operation: "extract".into(), path: path.clone(), dest: root.join(destination).display().to_string(),
                options: EngineOptions { selected, overwrite: overwrite.into(), control: Some(control.clone()), ..Default::default() },
                ..Default::default()
            };
            let actual = std::cell::Cell::new(false);
            let result = execute_archive_job_with_recycler(request, true, &control, |guard| {
                guard.unchanged()?;
                actual.set(true);
                Err("test does not use the system recycle bin".into())
            }).unwrap();
            let OperationResponse::Json(result) = result else { panic!("extraction has no JSON report"); };
            assert_eq!(actual.get(), expected_recycle);
            assert_eq!(result["recycled"], false);
            assert!(result["recycle_error"].is_string());
            assert_eq!(std::fs::read(root.join(destination).join("member.txt")).unwrap(), b"recycle completion test");
            assert_eq!(std::fs::read(&path).unwrap(), original);
        };
        run("all", vec![], "error", true);
        run("selected", vec!["member.txt".into()], "error", false);
        run("skip", vec![], "skip", false);
        std::fs::write(root.join("archive.z01"), b"not a real companion").unwrap();
        run("companion", vec![], "error", false);
    }
    #[test] fn pinned_zip_proof_rejects_ambiguous_and_split_end_records() {
        let temp = tempfile::tempdir().unwrap();
        let path = temp.path().join("end.zip");
        let mut classic = [0; 22];
        classic[..4].copy_from_slice(b"PK\x05\x06");
        std::fs::write(&path, classic).unwrap();
        assert_eq!(pinned_zip_entries(&File::open(&path).unwrap()).unwrap(), Some(0));
        let mut ambiguous = classic.to_vec();
        ambiguous[20] = 22;
        ambiguous.extend_from_slice(&classic);
        std::fs::write(&path, ambiguous).unwrap();
        assert!(pinned_zip_entries(&File::open(&path).unwrap()).is_err());
        classic[4] = 1;
        std::fs::write(&path, classic).unwrap();
        assert!(pinned_zip_entries(&File::open(&path).unwrap()).is_err());
    }
    #[test] fn cancelled_or_incomplete_extraction_cannot_commit_recycle() {
        let control=JobControl::new();
        assert!(verify_completed_files(&serde_json::json!({"files":2}),3,&control).is_err());
        assert!(verify_completed_files(&serde_json::json!({"files":3}),3,&control).is_ok());
        control.cancel();
        assert!(verify_completed_files(&serde_json::json!({"files":3}),3,&control).is_err());
        assert!(commit_recycle(&control).is_err());
        assert_ne!(control.snapshot().phase,"recycling");
        let request=Request{operation:"extract".into(),path:"does-not-exist.zip".into(),..Default::default()};
        assert_eq!(execute_job(request,true,&control,None,&mut Vec::new()).unwrap_err(),"operation cancelled");
    }
    #[test] fn failed_archive_preflight_preserves_source() {
        let path=std::env::temp_dir().join(format!("open-archive-recycle-failure-{}.zip",std::process::id()));
        let mut file=std::fs::OpenOptions::new().write(true).create_new(true).open(&path).unwrap();
        use std::io::Write;file.write_all(b"not a ZIP archive").unwrap();drop(file);
        let control=JobControl::new();
        let result=execute_job(Request{operation:"extract".into(),path:path.to_string_lossy().into_owned(),dest:path.with_extension("out").to_string_lossy().into_owned(),..Default::default()},true,&control,None,&mut Vec::new());
        assert!(result.is_err());assert_eq!(std::fs::read(&path).unwrap(),b"not a ZIP archive");
        std::fs::remove_file(path).unwrap();
    }
}
