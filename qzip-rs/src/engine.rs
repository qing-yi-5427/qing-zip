//! Multi-format operations through bundled NanaZip with official 7-Zip fallback.
//! No shell is used. Eligible archives decode through checked output handles.
mod compressed_tar;
mod tar_paths;
mod input_aliases;
#[cfg(nana_selected_worker)]
pub mod selected_worker;
#[cfg(nana_selected_worker)]
mod rar15_stored;
#[cfg(nana_selected_worker)]
mod owned_update;
#[cfg(windows)]
pub mod verification_lease;
#[cfg(windows)]
pub mod created_output;
#[cfg(windows)]
mod created_directories;
#[cfg(windows)]
pub mod nested;
#[cfg(windows)]
pub mod file_parts;
pub mod archive_properties;
#[cfg(windows)]
pub(crate) mod rar_repair;
#[cfg(windows)]
pub mod file_workspace;
mod file_workspace_ea;
mod file_workspace_efs;
mod file_workspace_compression;
mod file_workspace_sparse;
#[cfg(windows)]
mod file_workspace_transaction;
#[cfg(windows)]
mod archive_add;
#[cfg(windows)]
pub mod archive_move;
#[cfg(windows)]
pub mod archive_export;
#[cfg(windows)]
pub mod archive_export_local;
pub(crate) mod compression_parameters;
mod zip_threads;
mod bounded_archive_stage;
pub mod benchmark;
#[cfg(all(windows, target_pointer_width = "64"))]
pub mod deep_extract;
const RECOVERY_SPACE_HINT: &str =
    "恢复目录所在磁盘空间不足。请释放空间或调低预留空间后重试。如需更换恢复目录，请结束会话后重新开始。";
#[cfg(windows)]
pub mod recovery_files;
pub(crate) mod zip_volume_view;
mod zip_input_probe;
mod zip_projection;
pub use zip_projection::Conflict as NameConflict;
pub mod browse;
#[cfg(windows)]
pub(crate) mod edit_source;
#[cfg(windows)]
pub use edit_source::listing_revision;
#[cfg(windows)]
mod reviewed_input;
#[cfg(windows)]
pub use reviewed_input::ReviewedInput;
#[cfg(windows)]
pub(crate) fn recover_interrupted_edit(path:&std::path::Path)->Result<bool,String>{ edit_source::recover_missing(path) }
mod zip_preview;
mod zip_tiles;
#[cfg(windows)]
mod update_list;
mod edit_verify;
mod add_verify;
mod edit_members;
mod update_encryption;
mod compression_outputs;
#[cfg(windows)]
pub mod operation_preview;
pub use compression_outputs::plan_compression_outputs;
pub use zip_preview::ZipPreviewBatch;
#[cfg(windows)]
pub use crate::engine_stream::canonical_input_path;
pub(crate) use zip_volume_view::with_source as with_zip_source;
use serde::{Deserialize, Serialize};
use std::{
    collections::{BTreeMap, HashMap, HashSet},
    fs::{self, File},
    io::{Read, Seek, SeekFrom},
    path::{Path, PathBuf},
    process::{Command, Stdio},
    sync::{
        atomic::{AtomicBool, Ordering},
        Arc, Mutex,
    },
    thread,
    time::Duration,
};

/// Evidence for reusing plaintext previews between separately pinned reads.
#[cfg(windows)]
#[derive(PartialEq, Eq)]
pub enum PreviewRevision {
    Journal(u64, i64),
    Digest([u8; 32]),
}

#[cfg(windows)]
impl PreviewRevision {
    /// The caller holds a read handle that denies writers for this request.
    pub fn read(file: &File, index: u64) -> Option<Self> {
        if let Some((journal, usn)) = created_directories::read_revision(file, index) {
            return Some(Self::Journal(journal, usn));
        }
        // Bound the cost of cache validation on volumes without a usable journal.
        if file.metadata().ok()?.len() > 1024 * 1024 {
            return None;
        }
        use sha2::{Digest, Sha256};
        let mut input = file;
        let mut digest = Sha256::new();
        input.rewind().ok()?;
        let mut buffer = [0u8; 8192];
        loop {
            let count = input.read(&mut buffer).ok()?;
            if count == 0 { break; }
            digest.update(&buffer[..count]);
        }
        Some(Self::Digest(digest.finalize().into()))
    }
}

// Opt-in diagnostic timing; no paths, passwords or archive names are logged.
struct PhaseTimer(&'static str, Option<std::time::Instant>);
impl PhaseTimer {
    fn enabled() -> bool {
        static ENABLED: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
        *ENABLED.get_or_init(||std::env::var_os("OPEN_ARCHIVE_PROFILE").is_some_and(|v|v=="1"))
    }
    fn new(label: &'static str) -> Self {
        Self(label, Self::enabled().then(std::time::Instant::now))
    }
}
impl Drop for PhaseTimer {
    fn drop(&mut self) { if let Some(start)=self.1 {eprintln!("OA_PHASE {} {:.6}",self.0,start.elapsed().as_secs_f64());} }
}

/// Official p/q/r/x/y/z/w actions, with the existing Add behavior as default.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum UpdateMode {
    #[default]
    Add,
    Update,
    Fresh,
    Sync,
}
impl UpdateMode {
    fn actions(self) -> &'static str {
        match self {
            Self::Add => "p1q1r2x2y2z2w2",
            Self::Update => "p1q1r2x1y2z1w2",
            Self::Fresh => "p1q1r0x1y2z1w2",
            Self::Sync => "p1q0r2x1y2z1w2",
        }
    }
}

pub(crate) mod compression_times;
#[cfg(windows)]
mod create_input;
pub use compression_times::ArchiveTimestamp;

/// Counts from the inventory actually bound to an extraction source.
pub struct ExtractionInventory {
    pub entries: usize,
    pub files: usize,
    /// A complete extraction can still be a document or application package.
    pub application_container: bool,
}

/// Evidence consumed only after an extraction successfully publishes its output.
#[derive(Default)]
pub struct ExtractionPasswordUse {
    confirmed: AtomicBool,
}
impl ExtractionPasswordUse {
    pub(crate) fn confirm(&self) {
        self.confirmed.store(true, Ordering::Relaxed);
    }

    pub fn verified(&self, published_files: usize) -> bool {
        published_files != 0 && self.confirmed.load(Ordering::Relaxed)
    }
}

pub(crate) fn confirm_encrypted_output(entry: &Entry, evidence: Option<&ExtractionPasswordUse>) {
    if let Some(evidence) = evidence.filter(|_| entry.encrypted) {
        evidence.confirm();
    }
}

#[derive(Clone, Serialize, Deserialize)]
// A misspelled selection must not fall back to extracting the whole archive.
// Keep the same strict input policy as operations::Request.
#[serde(default, deny_unknown_fields)]
pub struct EngineOptions {
    #[cfg(windows)]
    #[serde(skip)]
    pub creation_capture: Option<created_output::CreationCapture>,
    #[cfg(windows)]
    #[serde(skip)]
    pub created_check: Option<created_output::CreatedCheck>,
    #[cfg(windows)]
    #[serde(skip)]
    pub verification_capture: Option<verification_lease::Capture>,
    #[cfg(windows)]
    #[serde(skip)]
    pub verification_reuse: Option<std::sync::Arc<verification_lease::VerifiedArchive>>,
    pub store_mtime: Option<bool>,
    pub store_ctime: Option<bool>,
    pub store_atime: Option<bool>,
    pub archive_timestamp: ArchiveTimestamp,
    /// Best-effort preservation while reading added input primary streams.
    /// Independent of timestamps stored in the archive; default is disabled.
    pub preserve_input_atime: bool,
    #[cfg(windows)]
    #[serde(skip)]
    pub input_atime_report: Option<Arc<Mutex<crate::source_access::Report>>>,
    pub update_mode: UpdateMode,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub reviewed_sync: Option<String>,
    /// Revision of the archive shown in the initiating tab, not a fresh read at submit.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub reviewed_archive: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub reviewed_source: Option<String>,
    #[serde(skip)]
    pub legacy_names: Option<Arc<AtomicBool>>,
    #[serde(skip)]
    pub name_choices: Option<Arc<std::sync::OnceLock<Vec<crate::zip_names::Candidate>>>>,
    /// Issued by the dedicated recovery command only, never accepted from IPC.
    #[serde(skip)]
    pub zip_salvage: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub reviewed_conflicts: Option<String>,
    #[serde(skip)]
    pub publication_conflicts: Option<String>,
    #[serde(skip)]
    pub verified_replacements: Option<Arc<HashMap<String, [u8; 32]>>>,
    /// In-process consent for the specific local targets in a two-pane copy.
    /// Never accepted from the CLI, saved settings or a serialized request.
    #[cfg(windows)]
    #[serde(skip)]
    pub reviewed_workspace: Option<Arc<file_workspace::ReviewedTargets>>,
    /// Confirmed local selection, independent of permission to overwrite a target.
    #[cfg(windows)]
    #[serde(skip)]
    pub reviewed_local_inputs: Option<Arc<file_workspace::ReviewedSelection>>,
    #[serde(skip)]
    pub extraction_outcomes: Option<Arc<ExtractionOutcomes>>,
    pub password: Option<String>,
    pub codepage: Option<u32>,
    pub threads: Option<u32>,
    pub level: Option<u8>,
    pub method: Option<String>,
    pub encryption: Option<String>,
    pub dictionary_bytes: Option<u64>,
    pub solid_block_bytes: Option<u64>,
    pub word_size: Option<u32>,
    pub solid: Option<bool>,
    pub header_encryption: Option<bool>,
    pub volume_bytes: Option<u64>,
    /// Optional ZIP/7z/TAR member roots, in the exact order of creation inputs.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub input_aliases: Vec<String>,
    pub selected: Vec<String>,
    /// error (default), overwrite, skip, rename.
    pub overwrite: String,
    #[serde(skip)]
    pub control: Option<JobControl>,
    #[serde(skip)]
    pub extraction_inventory: Option<Arc<std::sync::OnceLock<ExtractionInventory>>>,
    #[serde(skip)]
    pub extraction_password_use: Option<Arc<ExtractionPasswordUse>>,
    #[serde(skip)]
    pub zone_identifier: Option<crate::motw::ZoneIdentifier>,
    #[cfg(windows)]
    #[serde(skip)]
    pub edit_receipt: Option<nested::EditReceipt>,
}
impl Default for EngineOptions {
    fn default() -> Self {
        Self {
            #[cfg(windows)]
            creation_capture: None,
            #[cfg(windows)]
            created_check: None,
            #[cfg(windows)]
            verification_capture: None,
            #[cfg(windows)]
            verification_reuse: None,
            store_mtime: None, store_ctime: None, store_atime: None,
            archive_timestamp: ArchiveTimestamp::Default,
            preserve_input_atime: false,
            #[cfg(windows)]
            input_atime_report: None,
            update_mode: UpdateMode::Add,
            reviewed_sync: None,
            reviewed_archive: None,
            reviewed_source: None,
            legacy_names: None,
            name_choices: None,
            zip_salvage: false,
            reviewed_conflicts: None,
            publication_conflicts: None,
            verified_replacements: None,
            #[cfg(windows)]
            reviewed_workspace: None,
            #[cfg(windows)]
            reviewed_local_inputs: None,
            extraction_outcomes: None,
            password: None,
            codepage: None,
            threads: None,
            level: None,
            method: None,
            encryption: None,
            dictionary_bytes: None,
            solid_block_bytes: None,
            word_size: None,
            solid: None,
            header_encryption: None,
            volume_bytes: None,
            input_aliases: Vec::new(),
            selected: Vec::new(),
            overwrite: "error".into(),
            control: None,
            extraction_inventory: None,
            extraction_password_use: None,
            zone_identifier: None,
            #[cfg(windows)]
            edit_receipt: None,
        }
    }
}
#[derive(Clone, Default, Serialize)]
pub struct Progress {
    pub phase: String,
    pub percent: Option<u8>,
    pub message: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub context: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub deep: Option<DeepProgress>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub work: Option<ProgressWork>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub partial_output: Option<PartialOutput>,
}

/// A failed publication can leave verified files outside its rollback window.
/// No complete member-level retry plan can be inferred from these counts.
#[derive(Clone, Serialize)]
pub struct PartialOutput {
    pub destination: String,
    pub retained: usize,
    pub cleanup_incomplete: bool,
}

#[derive(Clone, Serialize)]
pub struct DeepProgress {
    pub archive: String,
    pub depth: usize,
}

#[derive(Clone, Serialize)]
pub struct ProgressWork {
    pub items_done: usize,
    pub items_total: usize,
    pub bytes_done: Option<u64>,
    pub bytes_total: Option<u64>,
}

/// Both ZIP repair and RAR recovery publish a new copy without replacing
/// the source. The desktop uses this phase to refuse a late cancellation.
pub const REPAIR_PUBLISHING: &str = "repair-publishing";

#[derive(Clone, Default)]
pub struct JobControl {
    #[cfg(windows)]
    pub creation_capture: Option<created_output::CreationCapture>,
    pub cancelled: Arc<AtomicBool>,
    pub progress: Arc<Mutex<Progress>>,
    /// Optional deep-session context; ordinary jobs leave this empty.
    pub context: Arc<Mutex<Option<(String, DeepProgress)>>>,
}
impl JobControl {
    pub fn new() -> Self {
        Self::default()
    }
    pub fn cancel(&self) {
        self.cancelled.store(true, Ordering::SeqCst);
    }
    /// Run only after verification, immediately before the no-clobber
    /// rename. Desktop cancellation sets the flag under the same lock.
    /// Release the lock before I/O and leave this phase through completion.
    pub(crate) fn begin_repair_publication(&self) -> Result<(), String> {
        let mut phase = self.progress.lock().unwrap_or_else(|e| e.into_inner());
        self.check()?;
        *phase = Progress {
            phase: REPAIR_PUBLISHING.into(),
            message: "正在保存修复副本，原包保持不变。此阶段不可取消。".into(),
            ..Progress::default()
        };
        Ok(())
    }
    pub fn snapshot(&self) -> Progress {
        let mut snapshot=self.progress
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .clone();
        if let Some((context, deep)) = self.context.lock().unwrap_or_else(|e| e.into_inner()).clone() {
            snapshot.context = Some(context);
            snapshot.deep = Some(deep);
        }
        snapshot
    }
    pub(crate) fn check(&self) -> Result<(), String> {
        if self.cancelled.load(Ordering::SeqCst) {
            Err("operation cancelled".into())
        } else {
            Ok(())
        }
    }
    pub(crate) fn set(&self, phase: &str, percent: Option<u8>, message: &str) {
        *self.progress.lock().unwrap_or_else(|e| e.into_inner()) = Progress {
            phase: phase.into(),
            percent,
            message: message.into(),
            ..Progress::default()
        };
    }
    fn report_partial(&self, destination: &Path, retained: usize, cleanup_incomplete: bool) {
        let mut progress = self.progress.lock().unwrap_or_else(|e| e.into_inner());
        progress.partial_output = Some(PartialOutput {
            destination: destination.to_string_lossy().into_owned(),
            retained,
            cleanup_incomplete,
        });
    }
    fn report_files(&self, phase: &str, name: &str, done: usize, total: usize, bytes_done: Option<u64>, bytes_total: Option<u64>) {
        let mut progress = self.progress.lock().unwrap_or_else(|e| e.into_inner());
        if progress.phase == phase && progress.work.as_ref().is_some_and(|work| work.items_done > done) {
            return;
        }
        *progress = Progress {
            phase: phase.into(),
            percent: (total != 0).then(|| (done.saturating_mul(100) / total) as u8),
            message: name.into(),
            work: Some(ProgressWork { items_done: done, items_total: total, bytes_done, bytes_total }),
            ..Progress::default()
        };
    }
    #[cfg(nana_selected_worker)]
    fn report_decoding(&self, name: &str, files: usize, files_total: usize, bytes: u64, bytes_total: u64) {
        let fraction = if bytes_total > 0 {
            bytes.saturating_mul(100) / bytes_total
        } else {
            files.saturating_mul(100) as u64 / files_total.max(1) as u64
        };
        *self.progress.lock().unwrap_or_else(|e| e.into_inner()) = Progress {
            phase: "decoding".into(),
            percent: Some(fraction.min(99) as u8),
            message: name.into(),
            work: Some(ProgressWork {
                items_done: files, items_total: files_total, bytes_done: Some(bytes), bytes_total: Some(bytes_total),
            }),
            ..Progress::default()
        };
    }
}
fn known_entry_size() -> bool { true }

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Entry {
    pub name: String,
    pub size: u64,
    /// False for formats whose decoded length is unavailable before decoding.
    #[serde(default = "known_entry_size")]
    pub size_known: bool,
    pub packed_size: u64,
    pub is_dir: bool,
    pub crc: String,
    pub encrypted: bool,
    pub modified: String,
    #[serde(default)]
    pub created: String,
    #[serde(default)]
    pub accessed: String,
    pub method: String,
    pub comment: String,
    pub attributes: String,
}
#[derive(Serialize)]
pub struct Capabilities {
    pub engine: String,
    pub backend: String,
    pub version: String,
    pub available: bool,
    pub read_formats: Vec<String>,
    pub write_formats: Vec<String>,
    pub features: Vec<String>,
    pub limitations: Vec<String>,
}

// Keep ARM64 validation side by side with the distributed x64 runtime.
// Neither the policy verifier nor the isolated worker trusts an on-disk manifest.
#[cfg(target_arch = "aarch64")]
pub const BUNDLED_NANA_DIR: &str = "runtime/nanazip-arm64";
#[cfg(not(target_arch = "aarch64"))]
pub const BUNDLED_NANA_DIR: &str = "runtime/nanazip";
#[cfg(target_arch = "aarch64")]
pub(crate) const NANA_PROVENANCE: &str = include_str!("../native/nana/provenance-arm64.json");
#[cfg(not(target_arch = "aarch64"))]
pub(crate) const NANA_PROVENANCE: &str = include_str!("../../runtime/nanazip/provenance.json");

pub fn executable() -> Result<PathBuf, String> {
    let policy = crate::machine_policy::scope();
    if policy.restricted() { return policy.official_executable(); }
    unrestricted_executable()
}

#[cfg(any(test, not(qing_packaged)))]
fn runtime_root(app: &Path, workspace: &Path, debug_build: bool) -> PathBuf {
    let adjacent = app.join("runtime");
    // A staged release is still a distributable even when the packager
    // writes it under checkout/dist. Only Cargo output may borrow the
    // development runtime. Never merge two partial sets of runtime files.
    let cargo_output = app.strip_prefix(workspace).is_ok_and(|relative| {
        ["target", "qzip-rs/target", "qzip-gui/target", "native/target", "native-model/target"]
            .iter().any(|root| relative.starts_with(root))
    });
    if adjacent.exists() || (!debug_build && !cargo_output) {
        adjacent
    } else {
        workspace.join("runtime")
    }
}

pub(crate) fn bundled_runtime() -> Result<PathBuf, String> {
    let executable = std::env::current_exe().map_err(|error| error.to_string())?;
    let app = executable.parent().ok_or("application directory unavailable")?;
    // Packaged applications must never consult or embed the builder's checkout.
    #[cfg(qing_packaged)]
    { Ok(app.join("runtime")) }
    #[cfg(not(qing_packaged))]
    {
        let workspace = Path::new(env!("CARGO_MANIFEST_DIR"))
            .parent()
            .ok_or("build source directory unavailable")?;
        Ok(runtime_root(app, workspace, cfg!(debug_assertions)))
    }
}

pub(crate) fn nana_in_runtime(runtime: &Path) -> PathBuf {
    runtime.join(Path::new(BUNDLED_NANA_DIR).file_name().unwrap())
}

#[cfg(test)]
#[test]
fn release_helpers_use_only_the_bundled_runtime() {
    let scratch = tempfile::tempdir().unwrap();
    let workspace = scratch.path().join("checkout");
    let target = workspace.join("target/release");
    let package = scratch.path().join("portable");
    assert_eq!(runtime_root(&package, &workspace, false), package.join("runtime"));
    assert_eq!(runtime_root(&target, &workspace, false), workspace.join("runtime"));
    let dist = workspace.join("dist/portable");
    let packaged_runtime = runtime_root(&dist, &workspace, false);
    assert_eq!(packaged_runtime, dist.join("runtime"));
    assert_eq!(nana_in_runtime(&packaged_runtime), dist.join(BUNDLED_NANA_DIR));
    let hardened = workspace.join("native/target/hardened/x86_64-pc-windows-msvc/release");
    assert_eq!(runtime_root(&hardened, &workspace, false), workspace.join("runtime"));

    // An installed or partially staged copy may not borrow the checkout's
    // template, including when its own runtime has no 7zip subdirectory.
    fs::create_dir_all(workspace.join("runtime/7zip")).unwrap();
    fs::write(workspace.join("runtime/7zip/7z.sfx"), b"inert template").unwrap();
    assert!(sfx_stub_in(&packaged_runtime).is_err());
    fs::create_dir_all(target.join("runtime")).unwrap();
    assert_eq!(runtime_root(&target, &workspace, true), target.join("runtime"));
    assert!(sfx_stub_in(&runtime_root(&target, &workspace, false)).is_err());
    #[cfg(target_arch = "x86_64")]
    assert_eq!(
        sfx_stub_in(&runtime_root(&hardened, &workspace, false)).unwrap(),
        workspace.join("runtime/7zip/7z.sfx")
    );
}

fn unrestricted_executable() -> Result<PathBuf, String> {
    let runtime = bundled_runtime()?;
    let mut paths = vec![
        nana_in_runtime(&runtime).join("NanaZip.Universal.Console.exe"),
        runtime.join("7zip").join("7z.exe"),
    ];
    if let Some(p) = std::env::var_os("ProgramFiles").map(PathBuf::from).filter(|dir| dir.is_absolute()) {
        paths.push(p.join("7-Zip").join("7z.exe"));
    }
    if cfg!(windows) {
        paths.push(PathBuf::from(r"C:\Program Files\7-Zip\7z.exe"));
    }
    paths
        .into_iter()
        .find(|p| usable_engine(p))
        .ok_or_else(|| format!("找不到可用的归档引擎。请从完整安装包恢复 {BUNDLED_NANA_DIR}，或安装兼容的 7-Zip。"))
}

#[cfg(not(all(windows, target_arch = "aarch64")))]
fn usable_engine(path: &Path) -> bool { path.is_file() }

#[cfg(all(windows, target_arch = "aarch64"))]
fn usable_engine(path: &Path) -> bool {
    // Windows on Arm can start an x64 console under emulation. The selected
    // native worker cannot load x64 DLLs, so only select an ARM64 console.
    let Ok(mut file) = File::open(path) else { return false };
    let mut dos = [0; 64];
    if file.read_exact(&mut dos).is_err() || &dos[..2] != b"MZ" { return false; }
    let pos = u32::from_le_bytes(dos[60..].try_into().unwrap());
    let mut header = [0; 6];
    file.seek(SeekFrom::Start(pos.into())).is_ok() && file.read_exact(&mut header).is_ok()
        && header == *b"PE\0\0\x64\xaa"
}

// Hash requests share the bounded subprocess output, cancellation and password
// redaction contract; only hash and codec discovery are accepted internally.
pub(crate) fn run_hash(args: &[String], opts: &EngineOptions) -> Result<Vec<u8>, String> {
    if !matches!(args.first().map(String::as_str), Some("h" | "i")) {
        return Err("hash or codec discovery command required".into());
    }
    run_program(unrestricted_executable()?, args, None, opts, None, false)
}

fn sfx_stub() -> Result<PathBuf, String> {
    sfx_stub_in(&bundled_runtime()?)
}

fn sfx_stub_in(runtime: &Path) -> Result<PathBuf, String> {
    let stub = runtime.join("7zip/7z.sfx");
    usable_engine(&stub)
        .then_some(stub)
        .ok_or_else(|| "找不到匹配的自解压模板。请从完整安装包恢复 runtime/7zip/7z.sfx。".into())
}
pub fn capabilities() -> Capabilities {
    let executable = executable();
    let extended = executable.as_ref().is_ok_and(|p| {
        p.file_name()
            .is_some_and(|name| name == "NanaZip.Universal.Console.exe")
    });
    let extended_read_formats: &[&str] = if extended {
        &["wasm", "romfs", "ufs", "ufs2", "ZealFS v1 (direct image)", ".NET single-file bundle (uncompressed)"]
    } else { &[] };
    let mut caps = Capabilities { engine:executable.as_ref().map(|p|p.display().to_string()).unwrap_or_default(), available:executable.is_ok(),
      backend:if extended {"NanaZip"} else {"7-Zip"}.into(),
      version:if extended {"7.0.1882.0 (core 26.05)"} else {"bundled 26.06 or installed fallback"}.into(),
      read_formats:["7z","zip","zipx (supported methods)","rar","rar5","tar","gzip","bzip2","xz","zstd","iso","udf","cab","wim","msi","nsis","arj","lzh","deb","rpm","dmg","vhd","vhdx","sfx","split"].iter().chain(extended_read_formats.iter()).map(|s|s.to_string()).collect(),
      write_formats:["zip","7z","tar","gzip","bzip2","xz","wim","sfx","tgz","tbz2","txz","tzst","zipx"].iter().map(|s|s.to_string()).collect(),
      features:["AES-256 ZIP/7z","optional encrypted 7z headers","split volumes","ZIP64","compression/extraction thread limits","7z dictionary and solid settings","selected extraction","archive integrity test","add/delete/rename","bounded preview","cancel/progress","codepage override","overwrite policies","source Zone.Identifier propagation"].iter().map(|s|s.to_string()).collect(),
      limitations:["RAR/LZH creation and arbitrary ZIPX codecs are unsupported by this engine; separate adapters handle some legacy formats","Selected extraction verifies all entries. Eligible ZIPs discard unselected data after verification. On Windows x64 or ARM64 with the matching NanaZip runtime, eligible split 7z archives also stage only selected files for unencrypted non-solid Copy, or single-coder LZMA and LZMA2 (solid or non-solid, optionally with 7z AES). Other layouts may require full temporary staging","Full ZIP/7z extraction and eligible selected split 7z extraction can claim a new directory after verification and publish verified files individually in their actual destination parents. Existing-directory moves require known sizes, serial publication, sufficient fallback space, ordinary NTFS storage/ACLs and exact metadata; unsupported cases retain copy publication","Archive symbolic links, hard links and alternate streams are rejected","NanaZip extended codecs require the bundled NanaZip runtime; official 7-Zip fallback and SFX support a smaller method set. Codec discovery does not imply every archive variant or encryption write method is supported","WASM, ROMFS, UFS and .NET bundle support requires bundled NanaZip. Verified .NET single-file bundle format v6: uncompressed entries can be extracted; compressed bundles are listing-only; standalone integrity test is unsupported for both","Passwords reach the main archive engine through an anonymous input pipe, not command arguments"].iter().map(|s|s.to_string()).collect() };
    // Reading an existing SFX does not require the creation template.
    if let Err(reason) = sfx_stub() {
        caps.write_formats.retain(|format| format != "sfx");
        caps.limitations.push(reason);
    }
    caps
}
fn absolute(path: &str) -> Result<PathBuf, String> {
    let p = PathBuf::from(path);
    Ok(if p.is_absolute() {
        p
    } else {
        std::env::current_dir().map_err(|e| e.to_string())?.join(p)
    })
}
pub(crate) fn control(opts: &EngineOptions) -> JobControl {
    let control = opts.control.clone().unwrap_or_default();
    #[cfg(windows)]
    let control = JobControl { creation_capture: opts.creation_capture.clone(), ..control };
    control
}
fn base(command: &str, opts: &EngineOptions) -> Result<Vec<String>, String> {
    if opts.level.is_some_and(|v| v > 49) {
        return Err("compression level cannot exceed 49".into());
    }
    if opts.threads == Some(0) || opts.volume_bytes == Some(0)
    {
        return Err("invalid compression settings".into());
    }
    if !["error", "overwrite", "skip", "rename"].contains(&opts.overwrite.as_str()) {
        return Err("invalid overwrite policy".into());
    }
    let mut a = vec![
        command.into(),
        "-y".into(),
        "-sccUTF-8".into(),
        "-spd".into(),
        "-bsp2".into(),
    ];
    if let Some(p) = &opts.password {
        crate::engine_password::validate(p)?;
        if crate::engine_password::needs_prompt_switch(command) {
            a.push("-p".into());
        }
    }
    if let Some(cp) = opts.codepage {
        a.push(format!("-mcp={cp}"));
    }
    // Creation already appends this in its format-specific argument builder.
    // Extraction/testing must pass the user's limit to the external decoder too.
    if matches!(command, "x" | "e" | "t") {
        if let Some(threads) = opts.threads { a.push(format!("-mmt={threads}")); }
    }
    Ok(a)
}
pub(crate) fn scrub(text: &str, opts: &EngineOptions) -> String {
    // A short password may be part of the engine's own diagnostic. Classify
    // before redaction, then discard the entire console output on auth errors.
    if opts.password.is_some() && crate::engine_password::password_error(text) {
        return "incorrect password or damaged encrypted archive".into();
    }
    let mut s = text.to_owned();
    if let Some(p) = &opts.password {
        s = s.replace(p, "[redacted]");
    }
    s
}
fn run(
    args: &[String],
    cwd: Option<&Path>,
    opts: &EngineOptions,
    output: Option<File>,
) -> Result<Vec<u8>, String> {
    run_program(executable()?, args, cwd, opts, output, false)
}
// Only a pinned source's type probe and a successfully guarded direct image
// may opt into the incomplete handler. This is never a user-supplied option.
fn run_with_zealfs(args: &[String], cwd: Option<&Path>, opts: &EngineOptions, output: Option<File>) -> Result<Vec<u8>, String> {
    run_program(executable()?, args, cwd, opts, output, true)
}
fn has_zealfs_handler(program: &Path) -> bool {
    program.file_name().is_some_and(|name| name.eq_ignore_ascii_case("NanaZip.Universal.Console.exe"))
}
/// Wait for exit readiness without imposing a fixed delay on a completed process.
/// The timeout still bounds progress updates and cancellation checks.
pub fn wait_for_process(child: &std::process::Child, timeout: Duration) -> std::io::Result<()> {
    #[cfg(windows)]
    {
        use std::os::windows::io::AsRawHandle;
        #[link(name = "Kernel32")]
        extern "system" { fn WaitForSingleObject(handle: *mut std::ffi::c_void, milliseconds: u32) -> u32; }
        // Child owns the valid process handle for the duration of this wait.
        let result = unsafe { WaitForSingleObject(child.as_raw_handle(), timeout.as_millis().min(u32::MAX as u128-1) as u32) };
        match result { 0 | 258 => Ok(()), _ => Err(std::io::Error::last_os_error()) }
    }
    #[cfg(not(windows))]
    { let _ = child; thread::sleep(timeout); Ok(()) }
}

#[cfg(nana_selected_worker)]
static ARCHIVE_SPAWN: Mutex<()> = Mutex::new(());

/// Keep first-party archive launches out of the temporary ZIP engine stdio
/// inheritance window. This lock is released before any process I/O or wait.
#[doc(hidden)]
pub fn spawn_archive_process(command: &mut Command) -> std::io::Result<std::process::Child> {
    #[cfg(nana_selected_worker)]
    let _guard = ARCHIVE_SPAWN.lock().unwrap_or_else(|poisoned| poisoned.into_inner());
    command.spawn()
}

fn run_program(
    program: PathBuf,
    args: &[String],
    cwd: Option<&Path>,
    opts: &EngineOptions,
    output: Option<File>,
    allow_zealfs: bool,
) -> Result<Vec<u8>, String> {
    read_engine_output(run_program_log(program, args, cwd, opts, output, allow_zealfs)?)
}

const OUTPUT_LIMIT: u64 = 64 * 1024 * 1024;

fn read_engine_output(file: File) -> Result<Vec<u8>, String> {
    let mut bytes = Vec::new();
    file.take(OUTPUT_LIMIT + 1).read_to_end(&mut bytes).map_err(|e| e.to_string())?;
    if bytes.len() as u64 > OUTPUT_LIMIT { return Err("engine listing exceeds supported limit".into()); }
    Ok(bytes)
}

fn run_program_log(
    program: PathBuf,
    args: &[String],
    cwd: Option<&Path>,
    opts: &EngineOptions,
    output: Option<File>,
    allow_zealfs: bool,
) -> Result<File, String> {
    run_program_log_with_directory(program, args, cwd, opts, output, allow_zealfs, false, None, None, EngineLifetime::Ordinary)
        .map(|(log, _)| log)
}
fn run_staged_decode(
    args: &[String],
    opts: &EngineOptions,
    output: Option<File>,
    allow_zealfs: bool,
    output_size: Option<u64>,
) -> Result<(), String> {
    let (log, _) = run_program_log_with_directory(
        executable()?, args, None, opts, output, allow_zealfs, false, output_size, None, EngineLifetime::Ordinary,
    )?;
    // Match the regular runner's output validation.
    read_engine_output(log)?;
    Ok(())
}

enum EngineLifetime {
    Ordinary,
    #[cfg(nana_selected_worker)]
    OwnedByCaller,
}

enum EngineProcess {
    Standard(std::process::Child),
    #[cfg(nana_selected_worker)]
    Owned(owned_update::Process),
}

impl EngineProcess {
    fn try_wait(&mut self) -> std::io::Result<Option<std::process::ExitStatus>> {
        match self {
            Self::Standard(child) => child.try_wait(),
            #[cfg(nana_selected_worker)]
            Self::Owned(child) => child.try_wait(),
        }
    }

    fn wait_ready(&self, timeout: Duration) -> std::io::Result<()> {
        match self {
            Self::Standard(child) => wait_for_process(child, timeout),
            #[cfg(nana_selected_worker)]
            Self::Owned(child) => child.wait_ready(timeout),
        }
    }

    fn stop(&mut self) {
        match self {
            Self::Standard(child) => { let _ = child.kill(); let _ = child.wait(); }
            #[cfg(nana_selected_worker)]
            Self::Owned(child) => { let _ = child.kill(); let _ = child.wait(); }
        }
    }

    fn send_password(&mut self, password: &str) -> Result<crate::engine_password::PasswordInput, String> {
        use crate::engine_password::PasswordInput;
        match self {
            Self::Standard(child) => PasswordInput::spawn(child, password),
            #[cfg(nana_selected_worker)]
            Self::Owned(child) => PasswordInput::spawn_writer(child.stdin.take().ok_or("engine password pipe missing")?, password),
        }
    }
}

#[allow(clippy::too_many_arguments)]
fn run_program_log_with_directory(
    program: PathBuf,
    args: &[String],
    cwd: Option<&Path>,
    opts: &EngineOptions,
    output: Option<File>,
    allow_zealfs: bool,
    collect_directory: bool,
    output_size: Option<u64>,
    stream_input: Option<File>,
    lifetime: EngineLifetime,
) -> Result<(File, Option<Vec<Entry>>), String> {
    let _timer = PhaseTimer::new("engine-process");
    let command = args.first().map(String::as_str);
    // This also covers the verifier launched by selective extraction through
    // run_staged_decode, in addition to explicit tests and archive updates.
    #[cfg(nana_selected_worker)]
    let lifetime = if command == Some("t") && stream_input.is_none() {
        EngineLifetime::OwnedByCaller
    } else {
        lifetime
    };
    let archive_command = !matches!(command, Some("h" | "i"));
    let policy = archive_command.then(crate::machine_policy::scope);
    if let Some(policy) = &policy {
        if policy.restricted() && program != policy.official_executable()? {
            return Err("machine format policy requires the verified NanaZip executable".into());
        }
    }
    let ctl = control(opts);
    ctl.check()?;
    if let Some(password) = &opts.password { crate::engine_password::validate(password)?; }
    let mut logs = tempfile::tempfile().map_err(|e| format!("cannot create engine output log: {e}"))?;
    let mut errors = tempfile::NamedTempFile::new().map_err(|e| format!("cannot create engine progress log: {e}"))?;
    let mut live_progress = engine_progress::LiveProgress::open(
        command,
        &errors,
        output.as_ref().zip(output_size),
    );
    let binary_output = output.is_some();
    let pipe = collect_directory.then(directory_capture::pipe).and_then(Result::ok);
    let (stdout, capture_files) = if let Some((reader, writer)) = pipe {
        (writer, Some((reader, logs.try_clone().map_err(|e| e.to_string())?)))
    } else {
        let stdout = match output {
            Some(file) => file,
            None => logs.try_clone().map_err(|e| e.to_string())?,
        };
        (stdout, None)
    };
    let mut guarded_args = args.to_vec();
    if binary_output && opts.password.is_none() && matches!(command, Some("x" | "e"))
        && !guarded_args.iter().any(|argument| argument.starts_with("-bso"))
    {
        // With -so, console messages are disabled by default. Route prompts
        // to the diagnostics file while keeping stdout for decoded bytes.
        guarded_args.insert(1, "-bso2".into());
    }
    zip_volume_view::apply_read_hint(&mut guarded_args);
    if !allow_zealfs && has_zealfs_handler(&program) && policy.as_ref().is_none_or(|p| p.handler_may_be_enabled("ZealFS"))
        && matches!(args.first().map(String::as_str), Some("l" | "t" | "x" | "e")) {
        guarded_args.insert(1, "-stxZealFS".into());
    }
    let mut cmd = Command::new(program);
    if stream_input.is_some() && opts.password.is_some() {
        return Err("archive stream input cannot carry password prompts".into());
    }
    let stderr = errors.as_file().try_clone().map_err(|e| e.to_string())?;
    cmd.args(&guarded_args);
    if let Some(c) = cwd {
        cmd.current_dir(c);
    }
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        const DETACHED_PROCESS: u32 = 0x00000008;
        const CREATE_NO_WINDOW: u32 = 0x08000000;
        // An ordinary NanaZip listing uses explicit UTF-8 and redirected
        // streams. It can run without allocating a hidden console host.
        let detached_listing = collect_directory
            && opts.password.is_none()
            && has_zealfs_handler(Path::new(cmd.get_program()))
            && policy.as_ref().is_some_and(|policy| !policy.restricted());
        cmd.creation_flags(if detached_listing { DETACHED_PROCESS } else { CREATE_NO_WINDOW });
    }
    let mut child = match lifetime {
        EngineLifetime::Ordinary => {
            let stdin = stream_input.map(Stdio::from).unwrap_or_else(|| {
                if opts.password.is_some() { Stdio::piped() } else { Stdio::null() }
            });
            EngineProcess::Standard(spawn_archive_process(cmd.stdin(stdin).stdout(Stdio::from(stdout)).stderr(Stdio::from(stderr)))
                .map_err(|e| format!("cannot launch archive engine: {e}"))?)
        }
        #[cfg(nana_selected_worker)]
        EngineLifetime::OwnedByCaller => {
            if stream_input.is_some() { return Err("owned archive process cannot carry archive stream input".into()); }
            EngineProcess::Owned(owned_update::Process::launch(&cmd, stdout, stderr, opts.password.is_some())
                .map_err(|e| format!("无法启动受当前任务控制的归档引擎：{e}"))?)
        }
    };
    #[cfg(test)]
    crate::machine_policy::child_started(cmd.get_program(), args.first().map(String::as_str).unwrap_or(""));
    // Retain the normal exclusive, delete-on-close diagnostic spool. No
    // pathname or shareable temporary file is introduced for this optimization.
    drop(cmd);
    let mut capture = if let Some((pipe, spool)) = capture_files {
        match DirectoryCapture::start(pipe, spool, ctl.clone()) {
            Ok(capture) => Some(capture),
            Err(error) => {
                child.stop();
                return Err(error);
            }
        }
    } else { None };
    let password_input = match opts.password.as_deref() {
        Some(password) => match child.send_password(password) {
            Ok(input) => Some(input),
            Err(error) => {
                child.stop();
                return Err(error);
            }
        },
        None => None,
    };
    let status = loop {
        if ctl.check().is_err() {
            child.stop();
            if let Some(input) = password_input { let _ = input.finish(); }
            return Err("operation cancelled".into());
        }
        if let Some(reader) = capture.as_mut().filter(|reader| reader.ended()) {
            child.stop();
            return Err(reader.finish().err()
                .unwrap_or_else(|| "archive directory reader stopped unexpectedly".into()));
        }
        match child.try_wait() {
            Ok(Some(s)) => break s,
            Ok(None) => {
                if let Some(progress) = &mut live_progress {
                    progress.sample(&ctl);
                }
                if let Err(e) = child.wait_ready(Duration::from_millis(40)) {
                    child.stop();
                    if let Some(input) = password_input { let _ = input.finish(); }
                    return Err(e.to_string());
                }
            }
            Err(e) => {
                child.stop();
                if let Some(input) = password_input { let _ = input.finish(); }
                return Err(e.to_string());
            }
        }
    };
    let password_result = password_input.map(|input| input.finish()).unwrap_or(Ok(()));
    let parsed = match capture.as_mut() {
        Some(capture) => capture.finish()?,
        None => None,
    };
    use std::io::{Seek, SeekFrom};
    // Child writers share these file positions. Rewind only after the child
    // exits; the live progress reader above has an independent position.
    logs.seek(SeekFrom::Start(0)).map_err(|e| e.to_string())?;
    if logs.metadata().map_err(|e| e.to_string())?.len() > OUTPUT_LIMIT {
        return Err("engine listing exceeds supported limit".into());
    }
    if !status.success() {
        let bytes = read_engine_output(logs)?;
        let errors = errors.as_file_mut();
        errors.seek(SeekFrom::Start(0)).map_err(|e| e.to_string())?;
        let mut err = String::new();
        errors.take(8192).read_to_string(&mut err).ok();
        if opts.password.is_none() && status.code() == Some(255)
            && crate::engine_password::stopped_at_prompt(&bytes, err.as_bytes()) {
            return Err("password required for encrypted archive".into());
        }
        return Err(scrub(
            &format!(
                "archive engine failed ({}): {} {}",
                status.code().unwrap_or(-1),
                String::from_utf8_lossy(&bytes)
                    .chars()
                    .take(4096)
                    .collect::<String>(),
                err
            ),
            opts,
        ));
    }
    password_result?;
    if let Some(policy) = &policy { policy.unchanged()?; }
    if collect_directory { ctl.check()?; }
    Ok((logs, parsed))
}
/// Resolve a member name to the same safe relative path used during extraction.
pub fn validate_name(name: &str) -> Result<PathBuf, String> {
    normalized_member_name(name).and_then(|name| crate::extract::member_path(&name))
}

fn normalized_member_name(name: &str) -> Result<std::borrow::Cow<'_, str>, String> {
    if name.starts_with(['/', '\\']) {
        return Err("absolute archive path rejected".into());
    }
    if name.split(['/', '\\']).any(|part| part == ".") {
        return Ok(name.split(['/', '\\']).filter(|part| *part != ".").collect::<Vec<_>>().join("/").into());
    }
    Ok(name.into())
}

/// Validate the proposed archive path using the same rules as a rename or add.
pub fn validate_new_member_name(name: &str) -> Result<PathBuf, String> {
    normalized_member_name(name).and_then(|name| crate::extract::relative_path(&name))
}
fn parse_listing(bytes: &[u8]) -> Result<Vec<Entry>, String> {
    let text = std::str::from_utf8(bytes).map_err(|_| "engine returned invalid UTF-8")?;
    if text.contains("\r\r\n") {
        // A carriage return within a value immediately before CRLF has
        // different line-end semantics at a record boundary. Preserve those
        // historical semantics without copying ordinary LF or CRLF listings.
        let normalized = text.replace("\r\n", "\n");
        return parse_listing_lines(normalized.split("\n\n").flat_map(|block| {
            block.lines().map(Some).chain(std::iter::once(None))
        }));
    }
    parse_listing_lines(text.lines().map(|line| {
        if line.is_empty() { None } else { Some(line) }
    }).chain(std::iter::once(None)))
}

fn parse_listing_lines<'a>(lines: impl Iterator<Item = Option<&'a str>>) -> Result<Vec<Entry>, String> {
    let mut result = Vec::new();
    let mut seen = HashSet::new();
    append_listing_lines(lines, &mut result, &mut seen)?;
    Ok(result)
}

fn append_listing_lines<'a>(
    lines: impl Iterator<Item = Option<&'a str>>,
    result: &mut Vec<Entry>,
    seen: &mut HashSet<String>,
) -> Result<(), String> {
    let mut props = listing_properties::Properties::default();
    for line in lines {
        if let Some(line) = line {
            if let Some((k, v)) = line.split_once(" = ") {
                if !props.insert(k, v) {
                    return Err("ambiguous archive entry metadata".into());
                }
            } else if !line.trim().is_empty() {
                return Err("unsupported archive filename or metadata".into());
            }
        } else {
            if let Some(name) = props.get(Field::Path) {
                if let Some(entry) = listing_entry(name, &props, seen)? {
                    result.push(entry);
                }
            }
            props.clear();
        }
    }
    Ok(())
}

mod directory_capture;
mod engine_progress;
mod listing_properties;
use directory_capture::DirectoryCapture;
use listing_properties::Field;

// The technical listing is already in a private file. Parse complete records
// in batches so its whole text never coexists in memory with the decoded tree.
fn large_directory(log: &mut File, ctl: &JobControl) -> Result<Option<Vec<Entry>>, String> {
    const BATCH: usize = 128 * 1024;
    let mut reader = (&mut *log).take(OUTPUT_LIMIT + 1);
    let mut buffer = Vec::with_capacity(BATCH * 2);
    let mut block = vec![0; BATCH];
    let mut consumed = 0;
    let mut entries = Vec::new();
    let mut seen = HashSet::new();
    loop {
        ctl.check()?;
        let count = reader.read(&mut block).map_err(|e| e.to_string())?;
        consumed += count as u64;
        if consumed > OUTPUT_LIMIT { return Err("engine listing exceeds supported limit".into()); }
        let start = buffer.len();
        buffer.extend_from_slice(&block[..count]);
        let end = if count == 0 {
            buffer.len()
        } else {
            let last_blank = (start..buffer.len()).rev().find(|&i| {
                buffer[i] == b'\n' && (buffer[..i].ends_with(b"\n") || buffer[..i].ends_with(b"\n\r"))
            });
            let Some(index) = last_blank else { continue; };
            index + 1
        };
        let parsed = std::str::from_utf8(&buffer[..end]).ok()
            .filter(|text| !text.contains("\r\r\n"))
            .is_some_and(|text| {
                let lines = text.lines().map(|line| (!line.is_empty()).then_some(line));
                append_listing_lines(lines.chain(std::iter::once(None)), &mut entries, &mut seen).is_ok()
            });
        if !parsed { break; }
        if count == 0 {
            if !entries.is_empty() { return Ok(Some(entries)); }
            break;
        }
        buffer.drain(..end);
    }
    // Preserve whole-list UTF-8 error precedence, unusual CR records and
    // anonymous stream headers by replaying the existing parser on fallback.
    log.rewind().map_err(|e| e.to_string())?;
    Ok(None)
}

fn listing_entry(
    name: &str,
    props: &listing_properties::Properties,
    seen: &mut HashSet<String>,
) -> Result<Option<Entry>, String> {
    if [Field::SymbolicLink, Field::HardLink, Field::AlternateStream]
        .into_iter()
        .any(|k| props.get(k).is_some_and(|s| !s.is_empty() && s != "-"))
    {
        return Err("archive links or alternate streams are unsupported".into());
    }
    let attrs = props.get(Field::Attributes).unwrap_or("");
    let size = match props.get(Field::Size).filter(|value| !value.is_empty()) {
        Some(value) => Some(value.parse::<u64>().map_err(|_| "invalid archive entry size")?),
        None => None,
    };
    // Keep a validated root until the final directory count is known. A
    // streaming parser can span many blocks, but all use the same seen set.
    let is_dir = validate_listing_member(name, props.get(Field::Folder) == Some("+"), attrs, size, seen)?.unwrap_or(true);
    Ok(Some(Entry {
        created: props.get(Field::Created).unwrap_or("").to_string(),
        accessed: props.get(Field::Accessed).unwrap_or("").to_string(),
        size_known: is_dir || size.is_some(),
        name: name.into(),
        size: size.unwrap_or(0),
        packed_size: props
            .get(Field::PackedSize)
            .and_then(|s| s.parse().ok())
            .unwrap_or(0),
        is_dir,
        crc: props.get(Field::Crc).unwrap_or("").to_string(),
        encrypted: props.get(Field::Encrypted) == Some("+"),
        modified: props.get(Field::Modified).unwrap_or("").to_string(),
        method: props.get(Field::Method).unwrap_or("").to_string(),
        comment: props.get(Field::Comment).unwrap_or("").to_string(),
        attributes: attrs.to_string(),
    }))
}
fn validate_listing_member(
    name: &str, folder: bool, attrs: &str, size: Option<u64>, seen: &mut HashSet<String>,
) -> Result<Option<bool>, String> {
    if attrs.starts_with('l') || attrs.contains(" lrwx") {
        return Err("archive symbolic link unsupported".into());
    }
    let is_dir = folder || attrs.starts_with('D') || attrs.starts_with('d') || name.ends_with('/');
    if matches!(name, "." | "./" | ".\\") {
        if !(folder || attrs.starts_with(['D','d'])) || size != Some(0) {
            return Err("archive root must be an empty directory".into());
        }
        // The empty key cannot name an ordinary extracted member.
        if !seen.insert(String::new()) {
            return Err("duplicate archive root directory".into());
        }
        return Ok(None);
    }
    if !seen.insert(path_key(&validate_name(name)?)) {
        return Err(format!("duplicate or case-colliding archive names: {name}"));
    }
    Ok(Some(is_dir))
}

fn unsupported_utc_listing_switch(error: &str) -> bool {
    // Older external engines can lack -slmu. Retry only the explicit command
    // line rejection of this one switch; never retry password/data/I/O errors.
    let Some(message) = error.strip_prefix("archive engine failed (7):") else {
        return false;
    };
    let Some((_, tail)) = message.split_once("Command Line Error:") else {
        return false;
    };
    let lines: Vec<_> = tail
        .lines()
        .map(str::trim)
        .filter(|line| !line.is_empty())
        .collect();
    matches!(
        lines.as_slice(),
        ["Unknown switch:" | "Unsupported switch:", "slmu" | "-slmu"]
    )
}

fn list_raw(path: &str, opts: &EngineOptions) -> Result<Vec<Entry>, String> {
    control(opts).check()?;
    let mut source = crate::engine_stream::pin(&absolute(path)?)?;
    read_directory(path, opts, &mut source).map(|(entries, _)| entries)
}
enum PayloadSource {
    Engine,
    EngineWithRoot,
    Gzip,
    #[cfg(nana_selected_worker)]
    Rar { _volumes: Vec<crate::engine_stream::PinnedSource> },
    VerifiedEmptyZip,
    OfficialZeal,
    VerifiedZeal(MemoryFiles),
}
fn list_raw_with_source(path: &str, opts: &EngineOptions, source: &mut File) -> Result<(Vec<Entry>, PayloadSource), String> {
    read_directory(path, opts, source)
}

fn verified_empty_zip(path: &str, opts: &EngineOptions, source: &mut File, ctl: &JobControl) -> Result<bool, String> {
    let policy = crate::machine_policy::scope();
    if policy.restricted() || opts.password.is_some() || opts.codepage.is_some()
        || !Path::new(path).extension().is_some_and(|e| e.eq_ignore_ascii_case("zip")) {
        return Ok(false);
    }
    let empty = zip_input_probe::canonical_empty(source, ctl)?;
    policy.unchanged()?;
    Ok(empty)
}

// A technical header still prints when its member selection matches nothing.
const TECHNICAL_HEADER_ONLY: &str = "-i!:ArchiveHeaderOnly:";

fn read_directory(
    path: &str, opts: &EngineOptions, source: &mut File,
) -> Result<(Vec<Entry>, PayloadSource), String> {
    let (mut entries, mut payload) = read_directory_records(path, opts, source)?;
    // Only one validated, empty directory marker can be present. Keep it
    // in the public-archive count for the post-extract recycle check, never
    // in a selection, output map or positional decoder plan.
    if matches!(payload, PayloadSource::Engine) {
        if let Some(index) = entries.iter().position(|entry|
            entry.is_dir && matches!(entry.name.as_str(), "." | "./" | ".\\")) {
            entries.remove(index);
            payload = PayloadSource::EngineWithRoot;
        }
    }
    Ok((entries, payload))
}
fn read_directory_records(
    path: &str, opts: &EngineOptions, source: &mut File,
) -> Result<(Vec<Entry>, PayloadSource), String> {
    let _timer = PhaseTimer::new("list-total");
    let ctl = control(opts);
    ctl.set("listing", None, "Reading archive directory");
    let raw_format = crate::stream_formats::raw_format(path);
    if raw_format.is_some() { crate::stream_formats::validate_raw_options(opts)?; }
    let mut args = base("l", opts)?;
    if verified_empty_zip(path, opts, source, &ctl)? {
        ctl.set("complete", Some(100), "Archive directory ready");
        return Ok((Vec::new(), PayloadSource::VerifiedEmptyZip));
    }
    #[cfg(nana_selected_worker)]
    if raw_format.is_none() && zip_volume_view::positioned_zip_hint(&absolute(path)?) {
        if let Some(entries) = selected_worker::zip_listing::try_list(source, opts, &ctl)? {
            ctl.set("complete", Some(100), "Archive directory ready");
            return Ok((entries, PayloadSource::Engine));
        }
    }
    #[cfg(nana_selected_worker)]
    if raw_format.is_none() {
        if let Some((entries, volumes)) = selected_worker::rar_listing::try_list(path, source, opts, &ctl)? {
            ctl.set("complete", Some(100), "Archive directory ready");
            let _volumes = volumes.into_iter().map(|(_, pin)| pin).collect();
            return Ok((entries, PayloadSource::Rar { _volumes }));
        }
    }
    let probe = if raw_format.is_none() && crate::machine_policy::scope().handler_may_be_enabled("ZealFS") && has_zealfs_handler(&executable()?) {
        Some(crate::zealfs_guard::SourceProbe::read(source)?)
    } else { None };
    let candidate = probe.as_ref().is_some_and(|p| p.is_candidate());
    // ISIZE and CRC in the final GZip trailer describe the last member only.
    // Do not apply them to the concatenated output or trust an extension.
    let gzip = raw_format.is_none() && !candidate && {
        let mut magic = [0u8; 3];
        source.rewind().map_err(|e| e.to_string())?;
        source.read_exact(&mut magic).is_ok() && magic == [0x1f, 0x8b, 8]
    };
    if gzip { args.push("-tgzip".into()); }
    if let Some(format) = raw_format { args.push(format!("-t{format}")); }
    args.extend([
        "-slt".into(),
        // UTC avoids NanaZip's millisecond-only local FILETIME conversion and
        // preserves the archive's full timestamp precision, including DST folds.
        "-slmu".into(),
        "--".into(),
        absolute(path)?.display().to_string(),
    ]);
    if !candidate { args.insert(1, "-ba".into()); }
    // Password prompts and format-discovery headers require the legacy
    // whole-output parser. Bare directories can be checked record by record.
    let stream_directory = !candidate && !gzip && raw_format.is_none() && opts.password.is_none() && cfg!(windows);
    let header_only = candidate && !crate::machine_policy::scope().restricted();
    if header_only {
        args.insert(args.len() - 2, TECHNICAL_HEADER_ONLY.into());
    }
    let (mut log, live_entries) = run_technical_listing_with_directory(&mut args, opts, candidate, stream_directory)?;
    if header_only {
        args.retain(|argument| argument != TECHNICAL_HEADER_ONLY);
    }
    if let Some(entries) = live_entries {
        ctl.set("complete", Some(100), "Archive directory ready");
        return Ok((entries, PayloadSource::Engine));
    }
    if !candidate && !gzip && raw_format.is_none() && opts.password.is_none()
        && log.metadata().map_err(|e| e.to_string())?.len() >= 1024 * 1024 {
        if let Some(entries) = large_directory(&mut log, &ctl)? {
            ctl.set("complete", Some(100), "Archive directory ready");
            return Ok((entries, PayloadSource::Engine));
        }
    }
    let listing = read_engine_output(log)?;
    let listing = if opts.password.is_some() {
        let payload = crate::engine_password::listing_payload(&listing);
        if payload.len() != listing.len() {
            if let Some(evidence) = &opts.extraction_password_use {
                evidence.confirm();
            }
        }
        payload
    } else { &listing };
    let bare_listing;
    let listing = if candidate {
        let kind = crate::zealfs_guard::first_type(listing)?;
        if kind.eq_ignore_ascii_case("ZealFS") {
            let (headers, body) = crate::zealfs_guard::header_payload(listing, true)?;
            let image = crate::zealfs_guard::check(&headers, source, probe.as_ref().unwrap())?
                .ok_or("missing direct ZealFS header")?;
            let policy = crate::machine_policy::scope();
            policy.unchanged()?;
            if policy.restricted() {
                let entries = parse_listing(body)?;
                if entries.len() != image.entries.len()
                    || expected_tree(&entries)? != expected_tree(&image.entries)?
                {
                    return Err("official ZealFS listing omits entries under the current machine policy".into());
                }
                ctl.set("complete", Some(100), "Archive directory ready");
                return Ok((entries, PayloadSource::OfficialZeal));
            }
            let files = image.files.into_iter().map(|(name, bytes)| (name, MemoryChunk::Owned(bytes))).collect();
            ctl.check()?;
            ctl.set("complete", Some(100), "Archive directory ready");
            return Ok((image.entries, PayloadSource::VerifiedZeal(files)));
        } else {
            if kind == "Split" {
                let (headers, _) = crate::zealfs_guard::header_payload(listing, true)?;
                crate::zealfs_guard::check(&headers, source, probe.as_ref().unwrap())?;
            }
            // A Z-prefixed ZIP/LZMA/etc is not ZealFS just because of magic.
            // Reuse the original bare protocol, excluding the broken handler.
            // Never parse non-ZealFS archive comments as technical metadata.
            args.insert(1, "-ba".into());
            bare_listing = run(&args, None, opts, None)?;
            if opts.password.is_some() { crate::engine_password::listing_payload(&bare_listing) } else { &bare_listing }
        }
    } else { listing };
    let mut out = parse_listing(listing)?;
    if let Some(format) = raw_format {
        if out.is_empty() {
            let name = Path::new(path).file_stem().and_then(|name| name.to_str())
                .ok_or("invalid stream filename")?.to_owned();
            validate_name(&name)?;
            out.push(Entry { created: String::new(), accessed: String::new(),
                name, size: 0, size_known: false,
                packed_size: fs::metadata(path).map_err(|error| error.to_string())?.len(),
                is_dir: false, crc: String::new(), encrypted: false, modified: String::new(),
                method: format.into(), comment: String::new(), attributes: String::new(),
            });
        }
        if out.len() != 1 || out[0].is_dir { return Err("invalid raw stream directory".into()); }
        ctl.set("complete", Some(100), "Stream metadata ready");
        return Ok((out, PayloadSource::Engine));
    }
    if gzip {
        if out.len() != 1 || out[0].is_dir { return Err("invalid gzip stream directory".into()); }
        out[0].size_known = false;
        out[0].size = 0;
        out[0].crc.clear();
        ctl.set("complete", Some(100), "Stream metadata ready");
        return Ok((out, PayloadSource::Gzip));
    }
    // Bzip2 and some raw streams have no stored name or uncompressed size.
    // 7-Zip emits an anonymous Size block; measure it rather than report empty.
    if out.is_empty() && String::from_utf8_lossy(&listing).starts_with("Size =") {
        let temp = tempfile::tempfile().map_err(|e| e.to_string())?;
        let mut decode = base("x", opts)?;
        decode.extend([
            "-so".into(),
            "--".into(),
            absolute(path)?.display().to_string(),
        ]);
        run(
            &decode,
            None,
            opts,
            Some(temp.try_clone().map_err(|e| e.to_string())?),
        )?;
        // Empty-name streams derive their name from the logical archive.
        // A numbered .xz.001 or .bz2.001 must lose both transport suffixes.
        let stream = Path::new(path);
        let stem = stream.file_stem().map(Path::new).ok_or("stream has no name")?;
        let numbered = stream.extension().is_some_and(|ext| ext == "001")
            && stem.extension().is_some_and(|ext| ["xz", "bz2", "bzip2", "gz", "gzip", "zst", "zstd"]
                .iter().any(|known| ext.eq_ignore_ascii_case(known)));
        let name = (if numbered { stem } else { stream }).file_stem()
            .ok_or("stream has no name")?
            .to_string_lossy()
            .into_owned();
        validate_name(&name)?;
        out.push(Entry { created: String::new(), accessed: String::new(),
            size_known: true,
            name,
            size: temp.metadata().map_err(|e| e.to_string())?.len(),
            packed_size: fs::metadata(path).map_err(|e| e.to_string())?.len(),
            is_dir: false,
            crc: String::new(),
            encrypted: false,
            modified: String::new(),
            method: "raw stream".into(),
            comment: String::new(),
            attributes: String::new(),
        });
    }
    ctl.set("complete", Some(100), "Archive directory ready");
    Ok((out, PayloadSource::Engine))
}

fn run_technical_listing(args: &mut Vec<String>, opts: &EngineOptions, allow: bool) -> Result<File, String> {
    run_technical_listing_with_directory(args, opts, allow, false).map(|(log, _)| log)
}
fn run_technical_listing_with_directory(
    args: &mut Vec<String>, opts: &EngineOptions, allow_zealfs: bool, collect_directory: bool,
) -> Result<(File, Option<Vec<Entry>>), String> {
    let execute = |args: &[String]| run_program_log_with_directory(
        executable()?, args, None, opts, None, allow_zealfs, collect_directory, None, None, EngineLifetime::Ordinary,
    );
    match execute(args) {
        Err(error) if unsupported_utc_listing_switch(&error) => {
            args.retain(|argument| argument != "-slmu");
            execute(args)
        }
        result => result,
    }
}
pub fn list_with_control(
    path: &str,
    opts: &EngineOptions,
    ctl: &JobControl,
) -> Result<Vec<Entry>, String> {
    let mut o = opts.clone();
    o.control = Some(ctl.clone());
    list(path, &o)
}
pub(crate) use selection::Selection;
mod selection;

// Classify paths whose individual directories can be safely pinned without
// changing their spelling. Ambiguous namespaces stay on std's fallback path.
#[cfg(windows)]
fn unambiguous_disk_path(path: &Path) -> Option<Vec<u16>> {
    use std::os::windows::ffi::OsStrExt;
    use std::path::{Component, Prefix};
    let verbatim = match path.components().next()? {
        Component::Prefix(p) => match p.kind() {
            Prefix::Disk(_) if path.is_absolute() => false,
            Prefix::VerbatimDisk(_) if path.is_absolute() => true,
            _ => return None,
        },
        _ => return None,
    };
    let wide: Vec<u16> = path.as_os_str().encode_wide().collect();
    if wide.contains(&0) {
        return None;
    }
    // Do not invent a verbatim prefix or normalize the caller's spelling.
    // Conservative component screening also excludes device names and streams.
    let start = if verbatim { 7 } else { 3 };
    if wide.len() < start || wide[start - 1] != b'\\' as u16 {
        return None;
    }
    for part in wide[start..].split(|c| *c == b'\\' as u16) {
        if part.is_empty() {
            continue;
        }
        if part.iter().any(|c| matches!(*c, 47 | 58 | 42 | 63))
            || matches!(part.last(), Some(32 | 46))
        {
            return None;
        }
        let stem = part.split(|c| *c == 46).next().unwrap();
        let name = String::from_utf16_lossy(stem).to_ascii_uppercase();
        if matches!(name.as_str(), "CON" | "PRN" | "AUX" | "NUL")
            || ((name.starts_with("COM") || name.starts_with("LPT"))
                && name.len() == 4
                && name.as_bytes()[3].is_ascii_digit())
        {
            return None;
        }
    }
    Some(wide)
}

// Raw Win32 attribute queries have a shorter limit for non-verbatim paths.
// Directory pinning uses std's long-path support and has no such restriction.
#[cfg(windows)]
pub(crate) fn attribute_query_path(path: &Path) -> Option<Vec<u16>> {
    use std::path::{Component, Prefix};
    let mut wide = unambiguous_disk_path(path)?;
    let verbatim = matches!(path.components().next(), Some(Component::Prefix(p)) if matches!(p.kind(), Prefix::VerbatimDisk(_)));
    if !verbatim && wide.len() + 1 >= 248 {
        return None;
    }
    wide.push(0);
    Some(wide)
}

#[cfg(windows)]
fn fresh_path_attributes(path: &Path) -> Option<u32> {
    #[link(name = "Kernel32")]
    extern "system" {
        fn GetFileAttributesW(path: *const u16) -> u32;
    }
    let wide = attribute_query_path(path)?;
    // SAFETY: wide is NUL-terminated with no interior NUL and remains alive.
    let attributes = unsafe { GetFileAttributesW(wide.as_ptr()) };
    if attributes == u32::MAX {
        // Let std retain its long-path, missing-file, sharing and error handling.
        None
    } else {
        Some(attributes)
    }
}

#[cfg(windows)]
fn fast_reparse_attribute(path: &Path) -> Option<bool> {
    fresh_path_attributes(path).map(|attributes| attributes & 0x400 != 0)
}

pub(crate) fn no_links(path: &Path) -> Result<(), String> {
    for p in path.ancestors() {
        #[cfg(windows)]
        if let Some(link) = fast_reparse_attribute(p) {
            if link {
                return Err(format!("linked output path rejected: {}", p.display()));
            }
            continue;
        }
        match fs::symlink_metadata(p) {
            Ok(m) => {
                let mut link = m.file_type().is_symlink();
                #[cfg(windows)]
                {
                    use std::os::windows::fs::MetadataExt;
                    link |= m.file_attributes() & 0x400 != 0;
                }
                if link {
                    return Err(format!("linked output path rejected: {}", p.display()));
                }
            }
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => {}
            Err(e) => return Err(e.to_string()),
        }
    }
    Ok(())
}
#[cfg(windows)]
pub(crate) fn directory_identity(file: &File) -> Result<(u32, u64), String> {
    directory_identity_and_attributes(file).map(|(identity, _)| identity)
}
#[cfg(windows)]
fn directory_identity_and_attributes(file: &File) -> Result<((u32, u64), u32), String> {
    use std::os::windows::io::AsRawHandle;
    #[link(name = "Kernel32")]
    extern "system" {
        fn GetFileInformationByHandle(handle: *mut std::ffi::c_void, info: *mut u32) -> i32;
    }
    // BY_HANDLE_FILE_INFORMATION consists of 13 DWORDs, including three FILETIMEs.
    let mut info = [0u32; 13];
    if unsafe { GetFileInformationByHandle(file.as_raw_handle(), info.as_mut_ptr()) } == 0 {
        return Err(std::io::Error::last_os_error().to_string());
    }
    Ok(((info[7], ((info[11] as u64) << 32) | info[12] as u64), info[0]))
}
#[cfg(windows)]
pub(crate) fn directory_attributes(file: &File) -> Result<u32, String> {
    use std::os::windows::{fs::MetadataExt, io::AsRawHandle};
    #[link(name = "Kernel32")]
    extern "system" {
        fn GetFileInformationByHandleEx(
            handle: *mut std::ffi::c_void,
            class: i32,
            info: *mut u32,
            size: u32,
        ) -> i32;
    }
    let mut info = [0u32; 2]; // FILE_ATTRIBUTE_TAG_INFO
    if unsafe { GetFileInformationByHandleEx(file.as_raw_handle(), 9, info.as_mut_ptr(), 8) } != 0 {
        Ok(info[0])
    } else {
        file.metadata()
            .map(|m| m.file_attributes())
            .map_err(|e| e.to_string())
    }
}
// Only operation-owned directory handles deny write/delete sharing: their checked reparse
// identity cannot change. Only direct parents of child-file publication are
// weakened to WRITE sharing; those handles re-query attributes on every check.
// Ancestors are checked root-first and file/missing leaves are never cached.
#[derive(Default)]
struct CheckedDirectories {
    // Internal creation snapshots retain a known complete directory inventory.
    // This changes storage capacity only, never private/owned qualification.
    #[cfg(windows)]
    archive_snapshot_pin_limit: Option<usize>,
    #[cfg(windows)]
    held: std::collections::HashMap<PathBuf, (File, bool)>,
    // Built on first publication only. This narrows the search to candidate
    // spellings; the live pin and its file identity remain authoritative.
    #[cfg(windows)]
    strong_aliases: Option<HashMap<String, Vec<PathBuf>>>,
    #[cfg(windows)]
    publication_parents: HashSet<PathBuf>,
    #[cfg(windows)]
    owned_roots: Vec<PathBuf>,
    #[cfg(windows)]
    owned_dirs: HashSet<PathBuf>,
    #[cfg(windows)]
    directory_receipts: HashMap<(u32, u64), usize>,
    #[cfg(windows)]
    selected_output_root: Option<PathBuf>,
    #[cfg(windows)]
    exclusive_claim: bool,
    #[cfg(windows)]
    direct_memory_claim: bool,
    #[cfg(windows)]
    created_output_dirs: Vec<(PathBuf, created_directories::Identity)>,
    // Only validated private stages qualify. Ordinary owned TempDirs may
    // inherit shared permissions and must keep full path checks.
    #[cfg(windows)]
    private_stages: HashSet<PathBuf>,
}
#[cfg(windows)]
impl Drop for CheckedDirectories {
    fn drop(&mut self) {
        use std::os::windows::{fs::OpenOptionsExt, io::AsRawHandle};
        if self.created_output_dirs.is_empty() { return; }
        self.held.clear();
        #[link(name = "Kernel32")]
        extern "system" {
            fn SetFileInformationByHandle(handle: *mut std::ffi::c_void, class: i32,
                info: *const std::ffi::c_void, size: u32) -> i32;
        }
        while let Some((path, created)) = self.created_output_dirs.pop() {
            // Match original ownership against this no-delete-sharing handle.
            // Windows also refuses to dispose of a directory that is not empty.
            let Ok(current) = fs::OpenOptions::new().access_mode(0x10080)
                .share_mode(3).custom_flags(0x02200000).open(path) else { continue };
            if !created.matches(&current)
                || !directory_attributes(&current).is_ok_and(|attrs| attrs & 0x410 == 0x10) { continue; }
            let delete: u8 = 1;
            unsafe { SetFileInformationByHandle(current.as_raw_handle(), 4, (&delete as *const u8).cast(), 1); }
        }
    }
}
impl CheckedDirectories {
    #[cfg(windows)]
    fn hold_directory(&mut self, path: PathBuf, file: File, weak: bool) {
        use std::collections::hash_map::Entry;
        let slot = self.held.entry(path);
        if let Some(index) = &mut self.strong_aliases {
            let was_strong = matches!(&slot, Entry::Occupied(old) if !old.get().1);
            // Use the key retained by the table, even if an equivalent path
            // with a different spelling was passed to replace a handle.
            let path = slot.key();
            if !weak && !was_strong {
                index.entry(path_key(path)).or_default().push(path.clone());
            } else if weak && was_strong {
                let key = path_key(path);
                if let Some(paths) = index.get_mut(&key) {
                    paths.retain(|candidate| candidate != path);
                    if paths.is_empty() {
                        index.remove(&key);
                    }
                }
            }
        }
        slot.insert_entry((file, weak));
    }

    #[cfg(windows)]
    fn strong_parent_aliases(&mut self, parent: &Path) -> Result<Vec<(PathBuf, (u32, u64))>, String> {
        let held = &self.held;
        let index = self.strong_aliases.get_or_insert_with(|| {
            let mut index = HashMap::<String, Vec<PathBuf>>::new();
            for (path, (_, weak)) in held {
                if !weak {
                    index.entry(path_key(path)).or_default().push(path.clone());
                }
            }
            index
        });
        index.get(&path_key(parent)).into_iter().flatten()
            .filter_map(|path| {
                let (file, weak) = held.get(path)?;
                (!weak).then(|| directory_identity(file).map(|id| (path.clone(), id)))
            })
            .collect()
    }

    #[cfg(windows)]
    fn private_metadata_parent(&self, parent: &Path) -> Option<&File> {
        if !self.private_stages.iter().any(|root| parent.starts_with(root)) {
            return None;
        }
        self.held.get(parent).and_then(|(file, weak)| (!*weak).then_some(file))
    }
    fn owned_root(root: &Path) -> Self {
        let mut guard = Self::default();
        #[cfg(windows)]
        guard.owned_roots.push(root.to_path_buf());
        #[cfg(not(windows))]
        let _ = root;
        guard
    }
    #[cfg(windows)]
    fn create_owned_output_dir(&self, path: &Path) -> Option<Result<File, String>> {
        let create=if self.exclusive_claim {crate::private_stage::create_journal_directory} else {crate::private_stage::create_output_directory};
        let parent = path.parent()?;
        let leaf = path.file_name()?;
        if let Some((pinned, _)) = self.held.get(parent) {
            return Some(create(pinned, leaf));
        }
        // Beyond the directory-pin cache, open each missing ancestor relative
        // to the nearest retained one. Keep the whole short chain through CREATE.
        let (anchor_path, anchor) = parent.ancestors()
            .find_map(|ancestor| self.held.get(ancestor).map(|(file, _)| (ancestor, file)))?;
        let mut transient = Vec::new();
        for name in parent.strip_prefix(anchor_path).ok()?.iter() {
            let previous = transient.last().unwrap_or(anchor);
            match crate::private_stage::open_output_directory(previous, name) {
                Ok(file) => transient.push(file),
                Err(error) => return Some(Err(error)),
            }
        }
        Some(create(transient.last().unwrap_or(anchor), leaf))
    }
    #[cfg(windows)]
    fn record_created_output_dir(
        &mut self,
        path: &Path,
        created: &File,
        proof: created_directories::Identity,
    ) -> Result<(u32, u64), String> {
        let identity = directory_identity(created)?;
        self.directory_receipts.insert(identity, self.created_output_dirs.len());
        self.created_output_dirs.push((path.to_owned(), proof));
        Ok(identity)
    }

    #[cfg(windows)]
    fn restore_created_directory_metadata(&mut self, path: &Path, entry: &Entry) -> Result<(), String> {
        use std::os::windows::fs::OpenOptionsExt;
        self.check(path)?;
        if self.exclusive_claim {
            let (handle, _) = self.held.get(path).ok_or("missing claimed output directory handle")?;
            let index = *self.directory_receipts.get(&directory_identity(handle)?)
                .ok_or("missing claimed output directory receipt")?;
            return self.created_output_dirs[index].1.restore_owned_metadata(entry);
        }

        // In existing destinations, metadata applies to new child directories
        // only. An alternate case spelling must resolve to their recorded identity.
        if self.directory_receipts.is_empty() {
            return Ok(());
        }
        let Ok(reader) = fs::OpenOptions::new()
            .access_mode(0x81)
            .share_mode(3)
            .custom_flags(0x02200000)
            .open(path) else { return Ok(()); };
        let (id, attrs) = directory_identity_and_attributes(&reader)?;
        let Some(&index) = self.directory_receipts.get(&id) else { return Ok(()); };
        let proof = &self.created_output_dirs[index].1;
        if attrs & 0x410 != 0x10 || !proof.matches(&reader) {
            return Ok(());
        }
        let writer = fs::OpenOptions::new()
            .access_mode(0x180)
            .share_mode(3)
            .custom_flags(0x02200000)
            .open(path).map_err(|e| e.to_string())?;
        if directory_identity(&writer)? != id {
            return Err("output directory identity changed".into());
        }
        restore_open_file_metadata(&writer, entry)
    }

    #[cfg(windows)]
    fn check_shared_pin(path: &Path, file: &File) -> Result<(), String> {
        if directory_attributes(file)? & 0x410 != 0x10 {
            return Err(format!("linked or changed output directory rejected: {}", path.display()));
        }
        Ok(())
    }

    // Only below a pinned, exclusively claimed root. Each new component is
    // strongly pinned before it can serve as the next FILE_CREATE parent.
    #[cfg(windows)]
    fn create_claimed_suffix(&mut self, prefix: &[&Path], pending: &[&Path]) -> Result<(), String> {
        use std::os::windows::fs::OpenOptionsExt;
        // Nothing here weakens an ancestor. Keep the root-first order and
        // re-read every shared pin both before and after each creation.
        let mut shared = Vec::new();
        for &path in prefix.iter().rev() {
            let (_, weak) = self.held.get(path).ok_or("missing claimed output ancestor")?;
            if *weak { shared.push(path); }
        }
        let recheck = |guards: &Self| -> Result<(), String> {
            for &path in &shared {
                let (file, _) = guards.held.get(path).ok_or("missing shared output ancestor")?;
                Self::check_shared_pin(path, file)?;
            }
            Ok(())
        };
        for &path in pending.iter().rev() {
            recheck(self)?;
            let parent = path.parent().ok_or("missing claimed output parent")?;
            let leaf = path.file_name().ok_or("missing claimed output name")?;
            let (parent_pin, _) = self.held.get(parent).ok_or("missing claimed output parent pin")?;
            let created = match crate::private_stage::create_journal_directory(parent_pin, leaf) {
                Ok(file) => file,
                Err(reason) => {
                    // FILE_CREATE cannot replace an existing leaf. Accept an
                    // alternate spelling only through the usual receipt check.
                    self.check(path)?;
                    if self.pinned(path) { continue; }
                    return Err(reason);
                }
            };
            let proof = created_directories::Identity::owned(&created)?;
            let expected = self.record_created_output_dir(path, &created, proof)?;
            self.owned_dirs.insert(path.to_owned());
            recheck(self)?;
            // The journal handle permits delete sharing. Independently pin
            // the current path, comparing the exact just-created identity.
            let pin = File::options().access_mode(0x81).share_mode(1)
                .custom_flags(0x02200000).open(path).map_err(|e| e.to_string())?;
            let (identity, attrs) = directory_identity_and_attributes(&pin)?;
            if identity != expected || attrs & 0x410 != 0x10 {
                return Err(format!("linked or changed output directory rejected: {}", path.display()));
            }
            self.hold_directory(path.to_owned(), pin, false);
        }
        Ok(())
    }

    fn create_dirs(&mut self, path: &Path) -> Result<(), String> {
        let components = path.ancestors().collect::<Vec<_>>();
        // check() walks the full chain root-first, including fresh checks of
        // shared handles. Start at the first unpinned component or the leaf
        // instead of querying the same retained prefix once per ancestor.
        let mut pending = components.as_slice();
        while let [rest @ .., parent] = pending {
            if rest.is_empty() || !self.pinned(parent) { break; }
            pending = rest;
        }
        #[cfg(windows)]
        if self.exclusive_claim && self.archive_snapshot_pin_limit.is_none()
            && self.selected_output_root.as_ref().is_some_and(|root| {
                pending.last().is_some_and(|first| *first != root.as_path() && first.starts_with(root))
            })
            && pending.iter().all(|part| !self.pinned(part) && !self.publication_parents.contains(*part))
            && unambiguous_disk_path(path).is_some()
        {
            return self.create_claimed_suffix(&components[pending.len()..], pending);
        }
        for &component in pending.iter().rev() {
            self.check(component)?;
            if self.pinned(component) {
                continue;
            }
            #[cfg(windows)]
            if self.selected_output_root.as_ref().is_some_and(|root| component.starts_with(root)) {
                if let Some(result) = self.create_owned_output_dir(component) {
                    match result {
                        Ok(created) => {
                            let proof = if self.exclusive_claim {
                                // If observation raced a foreign stream or failed, preserve
                                // the directory. An identity alone cannot prove it unchanged.
                                Some(created_directories::Identity::owned(&created)?)
                            } else if self.created_output_dirs.len() < 4096 {
                                Some(created_directories::Identity::Handle(created.try_clone().map_err(|e| e.to_string())?))
                            } else {
                                created_directories::Stamp::capture(&created)
                                    .map(created_directories::Identity::Journal)
                            };
                            if let Some(proof) = proof {
                                self.record_created_output_dir(component, &created, proof)?;
                            }
                            self.owned_dirs.insert(component.to_owned());
                            self.check(component)?;
                            continue;
                        }
                        Err(_) if !self.exclusive_claim && component.is_dir() => { self.check(component)?; continue; }
                        Err(_) if !self.exclusive_claim && component.symlink_metadata().is_ok_and(|metadata| metadata.is_file()) => {
                            return Err(output_parent_conflict(component));
                        }
                        Err(error) => return Err(error),
                    }
                }
                if self.exclusive_claim {
                    return Err("missing claimed output parent handle".into());
                }
            }
            match fs::create_dir(component) {
                Ok(()) => {
                    #[cfg(windows)]
                    self.owned_dirs.insert(component.to_owned());
                    self.check(component)?;
                }
                Err(error)
                    if error.kind() == std::io::ErrorKind::AlreadyExists && component.is_dir() =>
                {
                    self.check(component)?
                }
                Err(error) => return Err(error.to_string()),
            }
        }
        Ok(())
    }
    fn pinned(&self, path: &Path) -> bool {
        #[cfg(windows)]
        {
            self.held.contains_key(path)
        }
        #[cfg(not(windows))]
        {
            let _ = path;
            false
        }
    }
    fn allow_publication(&mut self, parent: &Path) -> Result<(), String> {
        #[cfg(windows)]
        {
            use std::os::windows::fs::{MetadataExt, OpenOptionsExt};
            self.publication_parents.insert(parent.to_path_buf());
            let aliases = self.strong_parent_aliases(parent)?;
            if !aliases.is_empty() {
                // Open while all strong aliases are still held. Compare identities
                // before replacing them; case folding alone never proves identity.
                match fs::OpenOptions::new()
                    .access_mode(0x81)
                    .share_mode(3)
                    .custom_flags(0x02200000)
                    .open(parent)
                {
                    Ok(handle) => {
                        let meta = handle.metadata().map_err(|e| e.to_string())?;
                        let identity = directory_identity(&handle)?;
                        if meta.file_attributes() & 0x400 != 0 || !meta.is_dir() {
                            return Err(format!(
                                "linked or changed output directory rejected: {}",
                                parent.display()
                            ));
                        }
                        if let Some((old, _)) = self.held.get(parent) {
                            if directory_identity(old)? != identity {
                                return Err("output directory identity changed".into());
                            }
                        }
                        for (alias, old_identity) in aliases {
                            if old_identity == identity {
                                self.publication_parents.insert(alias.clone());
                                self.hold_directory(
                                    alias,
                                    handle.try_clone().map_err(|e| e.to_string())?,
                                    true,
                                );
                            }
                        }
                        self.hold_directory(parent.to_path_buf(), handle, true);
                    }
                    Err(_) => {
                        // No incomplete alias transition: retain safety through
                        // fresh path checks; publication may correctly report the
                        // original sharing/permission failure.
                        self.held.remove(parent);
                        self.strong_aliases = None;
                        no_links(parent)?;
                    }
                }
            }
        }
        #[cfg(not(windows))]
        {
            let _ = parent;
        }
        Ok(())
    }
    // The parallel publisher prepares every directory first, then shares this
    // immutable handle table. Each caller still queries current weak attributes;
    // there is no metadata cache and no mutex around filesystem operations.
    fn check_prepared(&self, path: &Path) -> Result<(), String> {
        #[cfg(windows)]
        {
            use std::os::windows::fs::MetadataExt;
            if unambiguous_disk_path(path).is_some() {
                for part in path.ancestors().collect::<Vec<_>>().into_iter().rev() {
                    if let Some((handle, weak)) = self.held.get(part) {
                        if *weak {
                            Self::check_shared_pin(part, handle)?;
                        }
                    } else {
                        match fs::symlink_metadata(part) {
                            Ok(meta) if meta.file_attributes() & 0x400 != 0 => {
                                return Err(format!(
                                    "linked output path rejected: {}",
                                    part.display()
                                ))
                            }
                            Ok(_) => {}
                            Err(e) if e.kind() == std::io::ErrorKind::NotFound => {}
                            Err(e) => return Err(e.to_string()),
                        }
                    }
                }
                return Ok(());
            }
        }
        no_links(path)
    }
    fn check(&mut self, path: &Path) -> Result<(), String> {
        #[cfg(windows)]
        {
            use std::os::windows::fs::{MetadataExt, OpenOptionsExt};
            // Preserve std's handling of uncommon namespaces and ambiguous paths.
            if unambiguous_disk_path(path).is_some() {
                for part in path.ancestors().collect::<Vec<_>>().into_iter().rev() {
                    if let Some((handle, publication_parent)) = self.held.get(part) {
                        if *publication_parent {
                            Self::check_shared_pin(part, handle)?;
                        }
                        continue;
                    }
                    match fs::symlink_metadata(part) {
                        Ok(meta) => {
                            if meta.file_attributes() & 0x400 != 0 {
                                return Err(format!(
                                    "linked output path rejected: {}",
                                    part.display()
                                ));
                            }
                            let in_claim = self.exclusive_claim && self.selected_output_root.as_ref().is_some_and(|root| part.starts_with(root));
                            if meta.is_dir() && self.archive_snapshot_pin_limit.is_some_and(|limit|self.held.len()>=limit) {
                                return Err("creation snapshot directory pin budget exhausted".into());
                            }
                            if meta.is_dir() && (self.held.len() < self.archive_snapshot_pin_limit.unwrap_or(4096) || in_claim) {
                                let owned = in_claim || self.owned_dirs.contains(part)
                                    || self.owned_roots.iter().any(|root| part.starts_with(root));
                                // Shared ancestors and pre-existing output directories
                                // must not block unrelated applications' child renames.
                                let publication_parent =
                                    !owned || self.publication_parents.contains(part);
                                let lock = fs::OpenOptions::new()
                                    .access_mode(0x81) // FILE_LIST_DIRECTORY | FILE_READ_ATTRIBUTES
                                    .share_mode(if publication_parent { 3 } else { 1 })
                                    .custom_flags(0x02200000) // BACKUP_SEMANTICS | OPEN_REPARSE_POINT
                                    .open(part);
                                match lock {
                                    Ok(lock) => {
                                        let pinned = lock.metadata().map_err(|e| e.to_string())?;
                                        if pinned.file_attributes() & 0x400 != 0 || !pinned.is_dir()
                                        {
                                            return Err(format!(
                                                "linked or changed output directory rejected: {}",
                                                part.display()
                                            ));
                                        }
                                        if in_claim && !self.directory_receipts.contains_key(&directory_identity(&lock)?) {
                                            return Err(format!("foreign directory appeared in new destination: {}", part.display()));
                                        }
                                        self.hold_directory(part.to_path_buf(), lock, publication_parent);
                                    }
                                    // Existing applications may hold incompatible sharing handles.
                                    // Retain the original checks instead of weakening access.
                                    Err(error) if in_claim => return Err(error.to_string()),
                                    Err(_) => return no_links(path),
                                }
                            }
                        }
                        Err(e) if e.kind() == std::io::ErrorKind::NotFound => {}
                        Err(e) => return Err(e.to_string()),
                    }
                }
                return Ok(());
            }
        }
        no_links(path)
    }
}

/// Collect exceptions only. Unchanged outputs incur no per-member logging.
/// A receipt is sent only after the entire extraction has succeeded.
#[derive(Default)]
pub struct ExtractionOutcomes {
    skipped: Mutex<Vec<(PathBuf, String)>>,
    renamed: Mutex<Vec<(PathBuf, PathBuf)>>,
}

impl ExtractionOutcomes {
    fn record(&self, member: &str, requested: &Path, actual: Option<&Path>) {
        match actual {
            None => self.skipped.lock().unwrap_or_else(|e| e.into_inner()).push((requested.to_owned(), member.to_owned())),
            Some(path) if path != requested => self.renamed.lock().unwrap_or_else(|e| e.into_inner())
                .push((requested.to_owned(), path.to_owned())),
            _ => {}
        }
    }

    pub(crate) fn append_to(&self, result: &mut serde_json::Value) {
        let mut skipped = std::mem::take(&mut *self.skipped.lock().unwrap_or_else(|e| e.into_inner()));
        let renamed = std::mem::take(&mut *self.renamed.lock().unwrap_or_else(|e| e.into_inner()));
        skipped.sort_unstable();
        result["skipped"] = skipped.len().into();
        result["renamed"] = renamed.len().into();
        let (paths, members) = skipped.into_iter().map(|(path, member)| (
            serde_json::Value::String(path.to_string_lossy().into_owned()),
            serde_json::Value::String(member),
        )).unzip();
        result["skipped_paths"] = serde_json::Value::Array(paths);
        result["skipped_members"] = serde_json::Value::Array(members);
        result["renamed_paths"] = serde_json::Value::Array(renamed.into_iter()
            .map(|(from,to)| serde_json::json!({"from":from.to_string_lossy(),"to":to.to_string_lossy()})).collect());
    }
}

pub(crate) fn replace_target(path: &Path, opts: &EngineOptions) -> Result<bool, String> {
    if opts.overwrite != "overwrite" { return Ok(false); }
    #[cfg(windows)]
    if let Some(approved) = &opts.verified_replacements {
        return operation_preview::reviewed_replace(path, approved);
    }
    Ok(true)
}

pub(crate) fn choose_target(path: PathBuf, member: &str, opts: &EngineOptions) -> Result<Option<PathBuf>, String> {
    track_target(path, member, opts, |p| choose_target_checked(p, &opts.overwrite, &mut no_links))
}
fn track_target(path: PathBuf, member: &str, opts: &EngineOptions,
    choose: impl FnOnce(PathBuf) -> Result<Option<PathBuf>, String>) -> Result<Option<PathBuf>, String> {
    let Some(outcomes) = &opts.extraction_outcomes else { return choose(path); };
    let actual = choose(path.clone())?;
    outcomes.record(member, &path, actual.as_deref());
    Ok(actual)
}
fn choose_target_checked(
    path: PathBuf,
    policy: &str,
    check: &mut impl FnMut(&Path) -> Result<(), String>,
) -> Result<Option<PathBuf>, String> {
    choose_target_reserving(path, policy, check, |_| false)
}
fn choose_target_reserving(
    path: PathBuf,
    policy: &str,
    check: &mut impl FnMut(&Path) -> Result<(), String>,
    reserved: impl Fn(&Path) -> bool,
) -> Result<Option<PathBuf>, String> {
    check(&path)?;
    if !path.exists() {
        return Ok(Some(path));
    }
    match policy {
        "skip" => Ok(None),
        "overwrite" => {
            if path.is_dir() {
                Err("cannot overwrite directory with file".into())
            } else {
                Ok(Some(path))
            }
        }
        "rename" => {
            let stem = path.file_stem().unwrap_or_default().to_string_lossy();
            let ext = path
                .extension()
                .map(|s| format!(".{}", s.to_string_lossy()))
                .unwrap_or_default();
            for i in 1..10000 {
                let p = path.with_file_name(format!("{stem} ({i}){ext}"));
                if !reserved(&p) && !p.exists() {
                    check(&p)?;
                    return Ok(Some(p));
                }
            }
            Err("no free output name".into())
        }
        _ => Err(format!("destination exists: {}", path.display())),
    }
}
fn path_key(path: &Path) -> String {
    let mut key = path.to_string_lossy().replace('\\', "/");
    if key.is_ascii() {
        key.make_ascii_lowercase();
        key
    } else {
        key.to_lowercase()
    }
}

#[test]
fn path_keys_keep_separator_and_unicode_case_rules() {
    for raw in [r"Dir\FILE.txt", "Dir/File.txt", r"資料\İΣ", "Ä/FILE.☃"] {
        assert_eq!(path_key(Path::new(raw)), raw.replace('\\', "/").to_lowercase());
    }
}

// Include implicit directories and reject file/directory aliases before allowing
// the decoder to create anything, even when the conflicting entry is unselected.
fn expected_tree<'a>(
    entries: impl IntoIterator<Item = &'a Entry>,
) -> Result<BTreeMap<String, (bool, u64)>, String> {
    inspect_tree(entries, |_, _| {})
}

fn register_tree_member(
    tree: &mut BTreeMap<String, (bool, u64)>,
    rel: &Path,
    directory: bool,
    size: u64,
) -> Result<(), String> {
    let key = path_key(rel);
    if let Some((dir, _)) = tree.insert(key, (directory, size)) {
        if !dir || !directory {
            return Err("conflicting archive paths".into());
        }
    }
    for parent in rel
        .ancestors()
        .skip(1)
        .filter(|p| !p.as_os_str().is_empty())
    {
        if tree
            .insert(path_key(parent), (true, 0))
            .is_some_and(|(dir, _)| !dir)
        {
            return Err("archive file is also a directory".into());
        }
    }
    Ok(())
}

fn inspect_tree<'a>(
    entries: impl IntoIterator<Item = &'a Entry>,
    mut visit: impl FnMut(&'a Entry, &Path),
) -> Result<BTreeMap<String, (bool, u64)>, String> {
    let mut tree = BTreeMap::new();
    for e in entries {
        let rel = validate_name(&e.name)?;
        register_tree_member(&mut tree, &rel, e.is_dir, e.size)?;
        visit(e, &rel);
    }
    Ok(tree)
}

#[cfg(test)]
fn verify_stage(
    root: &Path,
    expected: &BTreeMap<String, (bool, u64)>,
    ctl: &JobControl,
) -> Result<(), String> {
    let mut guards = CheckedDirectories::default();
    verify_stage_checked(root, expected, ctl, &mut guards)
}
#[cfg(test)]
fn verify_stage_checked(
    root: &Path,
    expected: &BTreeMap<String, (bool, u64)>,
    ctl: &JobControl,
    guards: &mut CheckedDirectories,
) -> Result<(), String> {
    verify_stage_with_metadata(root, expected, ctl, guards, None, None)
}
#[cfg(test)]
fn checked_staged_metadata(
    path: &Path,
    guards: &mut CheckedDirectories,
) -> Result<fs::Metadata, String> {
    checked_staged_metadata_with_relative(path, guards, false)
}
fn checked_staged_metadata_with_relative(
    path: &Path,
    guards: &mut CheckedDirectories,
    permit_relative: bool,
) -> Result<fs::Metadata, String> {
    let parent = path.parent().ok_or("missing staged parent")?;
    #[cfg(windows)]
    let relative = if permit_relative {
        // Unsupported native opens retain the original complete path checks.
        // A successfully opened reparse leaf is rejected below, never retried.
        guards.private_metadata_parent(parent)
            .and_then(|handle| crate::private_stage::child_metadata(handle, path.file_name().unwrap_or_default()).ok())
    } else { None };
    #[cfg(not(windows))]
    let relative: Option<fs::Metadata> = { let _ = permit_relative; None };
    // Always query the current leaf; DirEntry metadata may be an older Windows
    // enumeration snapshot and must not be used as reparse/size evidence.
    let meta = match relative {
        Some(meta) => meta,
        None => {
            guards.check(parent)?;
            #[cfg(windows)]
            {
                use std::os::windows::fs::OpenOptionsExt;
                let file = fs::OpenOptions::new().access_mode(0x80).share_mode(7)
                    .custom_flags(0x02200000).open(path).map_err(|e| e.to_string())?;
                crate::private_stage::checked_metadata(&file)?
            }
            #[cfg(not(windows))]
            { fs::symlink_metadata(path).map_err(|e| e.to_string())? }
        }
    };
    let mut linked = meta.file_type().is_symlink();
    #[cfg(windows)]
    {
        use std::os::windows::fs::MetadataExt;
        linked |= meta.file_attributes() & 0x400 != 0;
    }
    if linked {
        return Err("linked decoded path rejected".into());
    }
    #[cfg(unix)]
    {
        use std::os::unix::fs::MetadataExt;
        if meta.is_file() && meta.nlink() != 1 {
            return Err("hard linked decoded file rejected".into());
        }
    }
    Ok(meta)
}
// The caller holds directory guards for a verified private stage. Write the
// stream through a fresh non-reparse handle, before the file becomes visible.
fn mark_staged_file(
    path: &Path,
    meta: &fs::Metadata,
    zone: Option<&crate::motw::ZoneIdentifier>,
) -> Result<(), String> {
    if zone.is_none_or(|z| !z.is_marked()) {
        return Ok(());
    }
    #[cfg(windows)]
    {
        use std::os::windows::fs::{MetadataExt, OpenOptionsExt};
        // WRITE_ATTRIBUTES works on readonly files. Deny DELETE continuously so
        // neither clearing readonly nor opening the data handle can follow a
        // swapped leaf. Attributes are changed through this pinned handle only.
        let pin = fs::OpenOptions::new()
            .access_mode(0x181)
            .share_mode(3)
            .custom_flags(0x00200000)
            .open(path)
            .map_err(|e| e.to_string())?;
        let current = pin.metadata().map_err(|e| e.to_string())?;
        if !current.is_file()
            || current.len() != meta.len()
            || current.file_attributes() & 0x400 != 0
        {
            return Err("linked or changed staged file rejected".into());
        }
        let original = current.permissions();
        if original.readonly() {
            let mut writable = original.clone();
            writable.set_readonly(false);
            pin.set_permissions(writable).map_err(|e| e.to_string())?;
        }
        let result = (|| {
            let file = fs::OpenOptions::new()
                .write(true)
                .share_mode(3)
                .custom_flags(0x00200000)
                .open(path)
                .map_err(|e| e.to_string())?;
            if directory_identity(&pin)? != directory_identity(&file)? {
                return Err("staged file changed before zone marking".into());
            }
            crate::motw::apply_to_file(&file, zone)
        })();
        if original.readonly() {
            pin.set_permissions(original).map_err(|e| e.to_string())?;
        }
        result
    }
    #[cfg(not(windows))]
    {
        let _ = (path, meta);
        Ok(())
    }
}

fn verify_stage_with_metadata(
    root: &Path,
    expected: &BTreeMap<String, (bool, u64)>,
    ctl: &JobControl,
    guards: &mut CheckedDirectories,
    entries: Option<&[Entry]>,
    zone: Option<&crate::motw::ZoneIdentifier>,
) -> Result<(), String> {
    let _timer = PhaseTimer::new("verify-and-metadata");
    ctl.report_files("verifying-stage", "", 0, expected.len(), None, None);
    let mut files = std::collections::HashMap::new();
    if let Some(entries) = entries {
        for entry in entries.iter().filter(|e| !e.is_dir) {
            files.insert(path_key(&validate_name(&entry.name)?), entry);
        }
    }
    let mut pending = vec![root.to_path_buf()];
    let mut found = HashSet::new();
    let interval = (expected.len() / 200).max(1);
    while let Some(dir) = pending.pop() {
        ctl.check()?;
        guards.check(&dir)?;
        for item in fs::read_dir(&dir).map_err(|e| e.to_string())? {
            ctl.check()?;
            let path = item.map_err(|e| e.to_string())?.path();
            let meta = checked_staged_metadata_with_relative(&path, guards, zone.is_none_or(|z| !z.is_marked()))?;
            let key = path_key(path.strip_prefix(root).map_err(|e| e.to_string())?);
            let &(is_dir, size) = expected
                .get(&key)
                .ok_or_else(|| format!("unexpected decoded path {key}"))?;
            if !found.insert(key.clone())
                || meta.is_dir() != is_dir
                || (!is_dir && (!meta.is_file() || meta.len() != size))
            {
                return Err("decoded tree does not match archive directory".into());
            }
            if is_dir {
                pending.push(path);
            } else {
                if zone.is_some() { mark_staged_file(&path, &meta, zone)?; }
                if let Some(entry) = files.get(&key) {
                    normalize_staged_entry(&path, entry, &meta, ctl, guards, zone.is_some_and(|zone| zone.is_marked()))?;
                }
            }
            let done = found.len();
            if done % interval == 0 || done == expected.len() {
                ctl.report_files("verifying-stage", "", done, expected.len(), None, None);
            }
        }
    }
    if found.len() != expected.len() {
        return Err("archive entries missing after decoding".into());
    }
    // Keep original reverse-listing semantics, including duplicate directory
    // metadata and implicit directories without an archive entry.
    if let Some(entries) = entries {
        if entries.iter().any(|entry| entry.is_dir) {
            ctl.set("staged-directory-metadata", None, "");
        }
        for entry in entries.iter().rev().filter(|e| e.is_dir) {
            ctl.check()?;
            let path = root.join(validate_name(&entry.name)?);
            guards.check(&path)?;
            let meta = checked_staged_metadata_with_relative(&path, guards, zone.is_none_or(|z| !z.is_marked()))?;
            normalize_staged_entry(&path, entry, &meta, ctl, guards, false)?;
        }
    }
    Ok(())
}

const MEMORY_ZIP_LIMIT: u64 = 64 * 1024 * 1024;
const MEMORY_ZIP_FILE_LIMIT: u64 = 8 * 1024 * 1024;
const MEMORY_ZIP_ENTRY_LIMIT: usize = 16_384;

// Hold this source across the independent listing and decoding. Failed locking
// or an ineligible container keeps the original decoder path.
fn locked_archive_source(path: &str, opts: &EngineOptions, limit: u64) -> Option<File> {
    if opts.password.is_some()
        || opts.codepage.is_some()
        || !["zip", "7z"].iter().any(|ext| {
            Path::new(path)
                .extension()
                .is_some_and(|s| s.eq_ignore_ascii_case(ext))
        })
    {
        return None;
    }
    no_links(&absolute(path).ok()?).ok()?;
    let mut options = fs::OpenOptions::new();
    options.read(true);
    #[cfg(windows)]
    {
        use std::os::windows::fs::OpenOptionsExt;
        options.share_mode(1).custom_flags(0x00200000); // no WRITE/DELETE; open reparse itself
    }
    let file = options.open(path).ok()?;
    let meta = file.metadata().ok()?;
    #[cfg(windows)]
    {
        use std::os::windows::fs::MetadataExt;
        if meta.file_attributes() & 0x400 != 0 {
            return None;
        }
    }
    if !meta.is_file() || meta.len() > limit {
        return None;
    }
    Some(file)
}
fn memory_archive_source(path: &str, opts: &EngineOptions) -> Option<File> {
    locked_archive_source(path, opts, MEMORY_ZIP_LIMIT)
}
fn zip_u16(bytes: &[u8], offset: usize) -> u16 {
    u16::from_le_bytes([bytes[offset], bytes[offset + 1]])
}
fn zip_u32(bytes: &[u8], offset: usize) -> u32 {
    u32::from_le_bytes(bytes[offset..offset + 4].try_into().unwrap())
}
fn ordinary_zip_extra(mut bytes: &[u8]) -> bool {
    while !bytes.is_empty() {
        if bytes.len() < 4 {
            return false;
        }
        let id = zip_u16(bytes, 0);
        let len = zip_u16(bytes, 2) as usize;
        if bytes.len() < len + 4 {
            return false;
        }
        // Only known timestamp/uid metadata. ZIP64, Unicode path overrides,
        // links, AES and all unknown extensions stay with the original engine.
        let payload = &bytes[4..len + 4];
        let known = match id {
            // Reserved DWORD followed by the three NTFS FILETIMEs, no unknown subtag.
            0x000a => {
                len == 32
                    && payload[..4] == [0, 0, 0, 0]
                    && zip_u16(payload, 4) == 1
                    && zip_u16(payload, 6) == 24
            }
            0x5455 => {
                len >= 1 && payload[0] & !7 == 0 && len == 1 + payload[0].count_ones() as usize * 4
            }
            0x7875 => {
                len >= 5
                    && payload[0] == 1
                    && (1..=8).contains(&payload[1])
                    && (2 + payload[1] as usize) < len
                    && (1..=8).contains(&payload[2 + payload[1] as usize])
                    && len == 3 + payload[1] as usize + payload[2 + payload[1] as usize] as usize
            }
            _ => false,
        };
        if !known {
            return false;
        }
        bytes = &bytes[len + 4..];
    }
    true
}
// Deliberately narrower than ZIP validity. Unknown layouts are not rejected;
// they simply use the existing engine. This check precedes ZipArchive allocation.
fn ordinary_zip_layout(bytes: &[u8], entries: &[Entry]) -> bool {
    ordinary_zip_layout_count(bytes, entries.len())
}
fn ordinary_zip_layout_count(bytes: &[u8], entry_count: usize) -> bool {
    if bytes.len() < 22 || entry_count > MEMORY_ZIP_ENTRY_LIMIT {
        return false;
    }
    let Some(end) = (bytes.len().saturating_sub(65557)..=bytes.len() - 22)
        .rev()
        .find(|&i| {
            bytes[i..i + 4] == *b"PK\x05\x06"
                && i + 22 + zip_u16(bytes, i + 20) as usize == bytes.len()
        })
    else {
        return false;
    };
    let eocd = &bytes[end..];
    if zip_u16(eocd, 4) != 0
        || zip_u16(eocd, 6) != 0
        || zip_u16(eocd, 8) as usize != entry_count
        || zip_u16(eocd, 10) as usize != entry_count
    {
        return false;
    }
    let central = zip_u32(eocd, 16) as usize;
    let length = zip_u32(eocd, 12) as usize;
    if length > 8 * 1024 * 1024 || central.checked_add(length) != Some(end) {
        return false;
    }
    let mut cursor = central;
    let mut ranges = Vec::new();
    for _ in 0..entry_count {
        if cursor + 46 > end || bytes[cursor..cursor + 4] != *b"PK\x01\x02" {
            return false;
        }
        let c = &bytes[cursor..end];
        let flags = zip_u16(c, 8);
        let method = zip_u16(c, 10);
        let name_len = zip_u16(c, 28) as usize;
        let extra_len = zip_u16(c, 30) as usize;
        let comment_len = zip_u16(c, 32) as usize;
        let next = cursor + 46 + name_len + extra_len + comment_len;
        if next > end
            || flags & !0x0806 != 0
            || !matches!(method, 0 | 8)
            || zip_u16(c, 34) != 0
            || zip_u32(c, 20) == u32::MAX
            || zip_u32(c, 24) == u32::MAX
        {
            return false;
        }
        let local = zip_u32(c, 42) as usize;
        if local + 30 > central || bytes[local..local + 4] != *b"PK\x03\x04" {
            return false;
        }
        let l = &bytes[local..central];
        let local_name = zip_u16(l, 26) as usize;
        let local_extra = zip_u16(l, 28) as usize;
        let data = local + 30 + local_name + local_extra;
        let data_end = data.checked_add(zip_u32(c, 20) as usize);
        if data > central
            || data_end.is_none_or(|n| n > central)
            || c[6..28] != l[4..26]
            || name_len != local_name
            || c[46..46 + name_len] != l[30..30 + local_name]
            || !ordinary_zip_extra(&c[46 + name_len..46 + name_len + extra_len])
            || !ordinary_zip_extra(&l[30 + local_name..30 + local_name + local_extra])
        {
            return false;
        }
        ranges.push((local, data_end.unwrap()));
        cursor = next;
    }
    if cursor != end {
        return false;
    }
    ranges.sort_unstable();
    let mut previous = 0;
    for (start, end) in ranges {
        if start != previous {
            return false;
        }
        previous = end;
    }
    previous == central
}

#[derive(Debug)]
enum MemoryChunk {
    Owned(Vec<u8>),
    VerifiedDeflate {
        archive: Arc<Vec<u8>>,
        range: std::ops::Range<usize>,
        size: usize,
        crc: u32,
    },
    Shared {
        bytes: Arc<Vec<u8>>,
        start: usize,
        end: usize,
    },
}
impl MemoryChunk {
    fn decoded(&self) -> Result<std::borrow::Cow<'_, [u8]>, String> {
        use std::borrow::Cow;
        match self {
            Self::Owned(bytes) => Ok(Cow::Borrowed(bytes)),
            Self::Shared { bytes, start, end } => Ok(Cow::Borrowed(&bytes[*start..*end])),
            Self::VerifiedDeflate { archive, range, size, crc } => {
                let bytes = miniz_oxide::inflate::decompress_to_vec_with_limit(&archive[range.clone()], (*size).max(1))
                    .map_err(|_| "invalid verified ZIP payload")?;
                if bytes.len() != *size || crc32fast::hash(&bytes) != *crc {
                    return Err("verified ZIP payload size or CRC changed".into());
                }
                Ok(Cow::Owned(bytes))
            }
        }
    }
    #[cfg(test)]
    fn is_empty(&self) -> bool {
        self.decoded().unwrap().is_empty()
    }
    #[cfg(test)]
    fn capacity(&self) -> usize {
        match self {
            Self::Owned(bytes) => bytes.capacity(),
            Self::Shared { bytes, .. } => bytes.capacity(),
            Self::VerifiedDeflate { archive, .. } => archive.capacity(),
        }
    }
}
type MemoryFiles = std::collections::HashMap<String, MemoryChunk>;

// The same conservative ZIP32 layout accepted by the bounded-memory path, but
// inspect headers through a locked file rather than allocating the packed file.
// ZIP64, split/encrypted entries, descriptors and unknown extras keep the engine.
fn ordinary_zip_file_layout(
    source: &mut File,
    entries: &[Entry],
    ctl: &JobControl,
) -> Result<bool, String> {
    ordinary_zip_file_layout_count(source, entries.len(), ctl)
}

fn ordinary_zip_file_layout_count(
    source: &mut File,
    entry_count: usize,
    ctl: &JobControl,
) -> Result<bool, String> {
    check_ordinary_zip_file_layout(source, entry_count, ctl, false)
}

fn check_ordinary_zip_file_layout(
    source: &mut File, entry_count: usize, ctl: &JobControl, parallel_test: bool,
) -> Result<bool, String> {
    fn at(source: &mut File, offset: u64, len: usize) -> Result<Vec<u8>, String> {
        source
            .seek(SeekFrom::Start(offset))
            .map_err(|e| e.to_string())?;
        let mut bytes = vec![0; len];
        source.read_exact(&mut bytes).map_err(|e| e.to_string())?;
        Ok(bytes)
    }
    let size = source.metadata().map_err(|e| e.to_string())?.len();
    if !(22..u32::MAX as u64).contains(&size) || entry_count > MEMORY_ZIP_ENTRY_LIMIT {
        return Ok(false);
    }
    let tail_len = size.min(65557) as usize;
    let tail = at(source, size - tail_len as u64, tail_len)?;
    let Some(end) = (0..=tail.len() - 22).rev().find(|&i| {
        tail[i..i + 4] == *b"PK\x05\x06" && i + 22 + zip_u16(&tail, i + 20) as usize == tail.len()
    }) else {
        return Ok(false);
    };
    let eocd = &tail[end..];
    let central = zip_u32(eocd, 16) as u64;
    let length = zip_u32(eocd, 12) as usize;
    if zip_u16(eocd, 4) != 0
        || zip_u16(eocd, 6) != 0
        || zip_u16(eocd, 8) as usize != entry_count
        || zip_u16(eocd, 10) as usize != entry_count
        || length > 8 * 1024 * 1024
        || central + length as u64 != size - tail_len as u64 + end as u64
    {
        return Ok(false);
    }
    let directory = at(source, central, length)?;
    let (mut unpacked, mut medium, mut large) = (0u64, 0, 0);
    let mut cursor = 0;
    let mut ranges = Vec::with_capacity(entry_count);
    for _ in 0..entry_count {
        ctl.check()?;
        if cursor + 46 > length || directory[cursor..cursor + 4] != *b"PK\x01\x02" {
            return Ok(false);
        }
        let c = &directory[cursor..];
        let name_len = zip_u16(c, 28) as usize;
        let extra_len = zip_u16(c, 30) as usize;
        let next = cursor + 46 + name_len + extra_len + zip_u16(c, 32) as usize;
        if next > length
            || zip_u16(c, 8) & !0x0806 != 0
            || !matches!(zip_u16(c, 10), 0 | 8)
            || zip_u16(c, 34) != 0
            || zip_u32(c, 20) == u32::MAX
            || zip_u32(c, 24) == u32::MAX
        {
            return Ok(false);
        }
        if parallel_test {
            let size = zip_u32(c, 24);
            unpacked += u64::from(size);
            medium += usize::from(size >= 128 * 1024);
            large += usize::from(size >= 512 * 1024);
        }
        let local = zip_u32(c, 42) as u64;
        if local + 30 > central {
            return Ok(false);
        }
        let l = at(source, local, 30)?;
        if l[..4] != *b"PK\x03\x04" {
            return Ok(false);
        }
        let local_name = zip_u16(&l, 26) as usize;
        let local_extra = zip_u16(&l, 28) as usize;
        let data = local + 30 + local_name as u64 + local_extra as u64;
        let data_end = data + zip_u32(c, 20) as u64;
        if data_end > central || name_len != local_name || c[6..28] != l[4..26] {
            return Ok(false);
        }
        let fields = at(source, local + 30, local_name + local_extra)?;
        if c[46..46 + name_len] != fields[..local_name]
            || !ordinary_zip_extra(&c[46 + name_len..46 + name_len + extra_len])
            || !ordinary_zip_extra(&fields[local_name..])
        {
            return Ok(false);
        }
        ranges.push((local, data_end));
        cursor = next;
    }
    // For an ordinary ZIP every member is an independent decoder group.
    // Mirror the native decoder_count size gates before loading the worker.
    if parallel_test && (unpacked < 8 * 1024 * 1024
        || (large < 3 && !(medium >= 32 && unpacked >= 16 * 1024 * 1024 && entry_count <= 1024))) {
        return Ok(false);
    }
    if cursor != length {
        return Ok(false);
    }
    ranges.sort_unstable();
    let mut previous = 0;
    for (start, end) in ranges {
        if start != previous {
            return Ok(false);
        }
        previous = end;
    }
    Ok(previous == central)
}

// A locked bounded view hides only the prefix/tail proven by the strict walk.
struct SelectedZipView {
    source: File, start: u64, length: u64, position: u64,
    cache_start: u64, cache: Vec<u8>,
}
impl Read for SelectedZipView {
    fn read(&mut self, bytes: &mut [u8]) -> std::io::Result<usize> {
        let amount = self.length.saturating_sub(self.position).min(bytes.len() as u64) as usize;
        if amount == 0 { return Ok(0); }
        if self.position < self.cache_start || self.position >= self.cache_start + self.cache.len() as u64 {
            // Publish the cache only after a complete successful read. A failed
            // refill cannot leave stale bytes addressable under a new offset.
            self.cache.clear();
            let size = (self.length - self.position).min(128 * 1024) as usize;
            self.source.seek(SeekFrom::Start(self.start + self.position))?;
            self.cache.resize(size, 0);
            if let Err(error) = self.source.read_exact(&mut self.cache) {
                self.cache.clear();
                return Err(error);
            }
            self.cache_start = self.position;
        }
        let offset = (self.position - self.cache_start) as usize;
        let count = amount.min(self.cache.len() - offset);
        bytes[..count].copy_from_slice(&self.cache[offset..offset + count]);
        self.position += count as u64;
        Ok(count)
    }
}
impl Seek for SelectedZipView {
    fn seek(&mut self, from: SeekFrom) -> std::io::Result<u64> {
        let next = match from {
            SeekFrom::Start(value) => i128::from(value),
            SeekFrom::Current(value) => i128::from(self.position) + i128::from(value),
            SeekFrom::End(value) => i128::from(self.length) + i128::from(value),
        };
        if next < 0 || next > i128::from(self.length) {
            return Err(std::io::Error::new(std::io::ErrorKind::InvalidInput, "seek outside verified ZIP"));
        }
        self.position = next as u64;
        Ok(self.position)
    }
}

// Preserve full-archive CRC verification, but never write unselected bytes to
// disk. Selection is intentionally not passed to the decoder's verification.
fn decode_selected_zip(
    source: Option<File>,
    entries: &[Entry],
    opts: &EngineOptions,
    root: &Path,
    guards: &mut CheckedDirectories,
    ctl: &JobControl,
) -> Result<bool, String> {
    let Some(mut source) = source else {
        return Ok(false);
    };
    if opts.selected.is_empty() { return Ok(false); }
    let (start, end) = if ordinary_zip_file_layout(&mut source, entries, ctl)? {
        (0, source.metadata().map_err(|e| e.to_string())?.len())
    } else if let Some(layout) = zip_input_probe::selected_layout(&mut source, ctl)? {
        (layout.start, layout.end)
    } else { return Ok(false); };
    let view = SelectedZipView { source, start, length: end - start, position: 0, cache_start: 0, cache: Vec::with_capacity(128 * 1024) };
    let mut archive = match zip::ZipArchive::new(view) {
        Ok(a) => a,
        Err(_) => return Ok(false),
    };
    if archive.offset() != 0
        || archive.len() != entries.len()
        || archive.has_duplicate_names()
        || archive.validate_header_consistency().is_err()
    {
        return Ok(false);
    }
    let expected = entries
        .iter()
        .map(|e| Ok((path_key(&validate_name(&e.name)?), e)))
        .collect::<Result<std::collections::HashMap<_, _>, String>>()?;
    let mut names = Vec::with_capacity(entries.len());
    let mut seen = HashSet::new();
    // Finish qualification before creating any files; unsupported archives fall
    // back without mixing output from two decoders.
    for i in 0..archive.len() {
        ctl.check()?;
        let m = archive.by_index_data(i).map_err(|e| e.to_string())?;
        let Ok(name) = std::str::from_utf8(m.name_raw()) else {
            return Ok(false);
        };
        let key = path_key(&validate_name(name)?);
        let Some(e) = expected.get(&key) else {
            return Ok(false);
        };
        let kind = m.unix_mode().map(|m| m & 0xf000).unwrap_or(0);
        if !seen.insert(key.clone())
            || m.encrypted()
            || m.is_symlink()
            || !matches!(kind, 0 | 0x4000 | 0x8000)
            || (kind == 0x4000 && !e.is_dir)
            || (kind == 0x8000 && e.is_dir)
            || m.is_dir() != e.is_dir
            || m.size() != e.size
            || (e.is_dir && e.size != 0)
            || m.external_attributes() & 0x400 != 0
            || (!e.is_dir && u32::from_str_radix(&e.crc, 16).ok() != Some(m.crc32()))
        {
            return Ok(false);
        }
        names.push(key);
    }
    let _timer = PhaseTimer::new("verify-selected-zip-stream");
    let files_total = expected.values().filter(|entry| !entry.is_dir).count();
    let bytes_total = expected.values().filter(|entry| !entry.is_dir).try_fold(0u64, |sum, entry| sum.checked_add(entry.size));
    let mut files_done = 0;
    let mut bytes_done = 0;
    ctl.report_files("verifying-files", "", 0, files_total, bytes_total.map(|_| 0), bytes_total);
    let mut buffer = vec![0u8; 1024 * 1024];
    let selection = Selection::new(&opts.selected);
    for (i, key) in names.into_iter().enumerate() {
        ctl.check()?;
        let e = expected[&key];
        let target = root.join(validate_name(&e.name)?);
        let keep = selection.contains_entry(e);
        let mut output = if keep && !e.is_dir {
            Some(create_staged_output(&target, guards)?)
        } else {
            None
        };
        if keep && e.is_dir {
            guards.create_dirs(&target)?;
        }
        let mut member = archive
            .by_index(i)
            .map_err(|e| format!("ZIP decode: {e}"))?;
        let mut hash = crc32fast::Hasher::new();
        let mut count = 0u64;
        loop {
            ctl.check()?;
            let n = member
                .read(&mut buffer)
                .map_err(|e| format!("ZIP integrity: {e}"))?;
            if n == 0 {
                break;
            }
            count = count
                .checked_add(n as u64)
                .ok_or("ZIP decoded size overflow")?;
            if count > e.size {
                return Err("ZIP decoded length mismatch".into());
            }
            hash.update(&buffer[..n]);
            if let Some(output) = output.as_mut() {
                std::io::Write::write_all(output, &buffer[..n]).map_err(|e| e.to_string())?;
            }
        }
        if count != e.size || hash.finalize() != member.crc32() {
            return Err("ZIP size or CRC mismatch".into());
        }
        if !e.is_dir {
            files_done += 1;
            if bytes_total.is_some() { bytes_done += count; }
            if files_done == 1 || files_done == files_total || files_done % 64 == 0 {
                ctl.report_files("verifying-files", &e.name, files_done, files_total,
                    bytes_total.map(|_| bytes_done), bytes_total);
            }
        }
    }
    ctl.check()?;
    Ok(true)
}

fn verified_zip_order<R: Read + Seek>(
    archive: &mut zip::ZipArchive<R>,
    entries: &[Entry],
    ctl: &JobControl,
) -> Result<Option<Vec<usize>>, String> {
    if archive.offset() != 0
        || archive.len() != entries.len()
        || archive.has_duplicate_names()
        || archive.validate_header_consistency().is_err()
    {
        return Ok(None);
    }
    let expected = entries
        .iter()
        .enumerate()
        .map(|(i, e)| Ok((path_key(&validate_name(&e.name)?), i)))
        .collect::<Result<std::collections::HashMap<_, _>, String>>()?;
    let mut names = Vec::with_capacity(entries.len());
    let mut seen = vec![false; entries.len()];
    for i in 0..archive.len() {
        ctl.check()?;
        let member = archive.by_index_data(i).map_err(|e| e.to_string())?;
        let Ok(name) = std::str::from_utf8(member.name_raw()) else {
            return Ok(None);
        };
        let key = path_key(&validate_name(name)?);
        let Some(&index) = expected.get(&key) else {
            return Ok(None);
        };
        let entry = &entries[index];
        let kind = member.unix_mode().map(|m| m & 0xf000).unwrap_or(0);
        if std::mem::replace(&mut seen[index], true)
            || member.encrypted()
            || member.is_symlink()
            || !matches!(kind, 0 | 0x4000 | 0x8000)
            || (kind == 0x4000 && !entry.is_dir)
            || (kind == 0x8000 && entry.is_dir)
            || member.is_dir() != entry.is_dir
            || member.size() != entry.size
            || !matches!(
                member.compression(),
                zip::CompressionMethod::Stored | zip::CompressionMethod::Deflated
            )
            || member.external_attributes() & 0x400 != 0
            || (!entry.is_dir && u32::from_str_radix(&entry.crc, 16).ok() != Some(member.crc32()))
        {
            return Ok(None);
        }
        names.push(index);
    }
    if seen.contains(&false) {
        return Ok(None);
    }
    Ok(Some(names))
}

fn decode_memory_zip(
    source: Option<File>,
    entries: &[Entry],
    opts: &EngineOptions,
    ctl: &JobControl,
) -> Result<Option<MemoryFiles>, String> {
    let Some(mut source) = source else {
        return Ok(None);
    };
    let files = entries.iter().filter(|e| !e.is_dir).count();
    let size = entries
        .iter()
        .try_fold(0u64, |sum, e| sum.checked_add(e.size));
    if files < 128
        || entries.len() > MEMORY_ZIP_ENTRY_LIMIT
        || size.is_none_or(|n| n > MEMORY_ZIP_LIMIT)
        || entries
            .iter()
            .any(|e| e.encrypted || e.size > MEMORY_ZIP_FILE_LIMIT || (e.is_dir && e.size != 0))
    {
        return Ok(None);
    }
    ctl.check()?;
    let mut bytes = Vec::new();
    let length = source.metadata().map_err(|e| e.to_string())?.len();
    if length > MEMORY_ZIP_LIMIT {
        return Ok(None);
    }
    bytes
        .try_reserve_exact(length as usize)
        .map_err(|e| e.to_string())?;
    if bytes.capacity() as u64 > MEMORY_ZIP_LIMIT {
        return Ok(None);
    }
    bytes.resize(length as usize, 0);
    for chunk in bytes.chunks_mut(65536) {
        ctl.check()?;
        source.read_exact(chunk).map_err(|e| e.to_string())?;
    }
    ctl.check()?;
    if source.read(&mut [0u8; 1]).map_err(|e| e.to_string())? != 0
        || !ordinary_zip_layout(&bytes, entries)
    {
        return Ok(None);
    }
    // Keep compact compressed members after the full integrity pass. Only
    // bounded small members qualify, so publication needs at most one member
    // of scratch per worker. Other ZIP layouts keep the normal decoded cache.
    let keep_packed = opts.selected.is_empty() && size.is_some_and(|total| total >= 16 * 1024 * 1024 && length <= total / 2)
        && entries.iter().all(|entry| entry.size <= 256 * 1024);
    let packed = Arc::new(bytes);
    let mut archive = match zip::ZipArchive::new(std::io::Cursor::new(packed.as_slice())) {
        Ok(a) => a,
        Err(_) => return Ok(None),
    };
    let Some(names) = verified_zip_order(&mut archive, entries, ctl)? else {
        return Ok(None);
    };
    ctl.set(
        "decoding",
        None,
        "Verifying complete archive in bounded memory",
    );
    let mut contents = MemoryFiles::with_capacity(if opts.selected.is_empty() { files } else { opts.selected.len().min(files) });
    let selection = Selection::new(&opts.selected);
    let mut discard = Vec::new();
    let mut allocated = if keep_packed { packed.capacity() as u64 } else { 0 };
    for (i, index) in names.into_iter().enumerate() {
        ctl.check()?;
        let entry = &entries[index];
        let mut member = archive
            .by_index(i)
            .map_err(|e| format!("ZIP decode: {e}"))?;
        let keep = !entry.is_dir && selection.contains(&entry.name);
        let mut data = if keep && !keep_packed { Vec::new() } else { std::mem::take(&mut discard) };
        data.clear();
        data.try_reserve_exact(entry.size as usize).map_err(|e| e.to_string())?;
        // Count retained payloads plus the largest reusable discard buffer.
        let resident = allocated.checked_add(data.capacity() as u64)
            .and_then(|n| n.checked_add(discard.capacity() as u64))
            .ok_or("ZIP memory budget exceeded")?;
        if resident > MEMORY_ZIP_LIMIT {
            return Err("ZIP memory budget exceeded".into());
        }
        data.resize(entry.size as usize, 0);
        let mut filled = 0;
        while filled < data.len() {
            ctl.check()?;
            let limit = (filled + 65536).min(data.len());
            let count = member
                .read(&mut data[filled..limit])
                .map_err(|e| format!("ZIP integrity: {e}"))?;
            if count == 0 {
                return Err("ZIP decoded length mismatch".into());
            }
            filled += count;
        }
        // A nonempty read to EOF is mandatory, including empty entries: it
        // finalizes the decoder and CRC rather than stopping at advertised size.
        if member
            .read(&mut [0u8; 1])
            .map_err(|e| format!("ZIP integrity: {e}"))?
            != 0
            || crc32fast::hash(&data) != member.crc32()
        {
            return Err("ZIP size or CRC mismatch".into());
        }
        if keep && keep_packed {
            let start = member.data_start().and_then(|v| usize::try_from(v).ok()).ok_or("missing ZIP payload offset")?;
            let length = usize::try_from(member.compressed_size()).map_err(|_| "invalid ZIP payload length")?;
            let end = start.checked_add(length).filter(|&n| n <= packed.len()).ok_or("invalid ZIP payload range")?;
            let chunk = match member.compression() {
                zip::CompressionMethod::Stored if length == data.len() => MemoryChunk::Shared { bytes: packed.clone(), start, end },
                zip::CompressionMethod::Deflated => MemoryChunk::VerifiedDeflate { archive: packed.clone(), range: start..end, size: data.len(), crc: member.crc32() },
                _ => return Err("unexpected ZIP method after verification".into()),
            };
            contents.insert(path_key(&validate_name(&entry.name)?), chunk);
            discard = data;
        } else if keep {
            allocated += data.capacity() as u64;
            contents.insert(path_key(&validate_name(&entry.name)?), MemoryChunk::Owned(data));
        } else {
            discard = data;
        }
    }
    ctl.check()?;
    Ok(Some(contents))
}

struct SevenMemoryPlan {
    data: Vec<u8>,
    parsed: crate::sevenz::MemoryArchive,
    order: Vec<usize>,
}

fn prepare_memory_sevenz(
    source: Option<File>,
    entries: &[Entry],
    ctl: &JobControl,
) -> Result<Option<SevenMemoryPlan>, String> {
    let Some(mut source) = source else {
        return Ok(None);
    };
    let count = entries.iter().filter(|e| !e.is_dir).count();
    let total = entries
        .iter()
        .try_fold(0u64, |sum, e| sum.checked_add(e.size));
    if count < 128
        || entries.len() > MEMORY_ZIP_ENTRY_LIMIT
        || total.is_none_or(|n| n > MEMORY_ZIP_LIMIT)
        || entries
            .iter()
            .any(|e| e.encrypted || e.size > MEMORY_ZIP_FILE_LIMIT || (e.is_dir && e.size != 0))
    {
        return Ok(None);
    }
    ctl.check()?;
    let length = source.metadata().map_err(|e| e.to_string())?.len();
    if length > MEMORY_ZIP_LIMIT {
        return Ok(None);
    }
    let mut data = Vec::new();
    data.try_reserve_exact(length as usize)
        .map_err(|e| e.to_string())?;
    if data.capacity() as u64 > MEMORY_ZIP_LIMIT {
        return Ok(None);
    }
    data.resize(length as usize, 0);
    for chunk in data.chunks_mut(65536) {
        ctl.check()?;
        source.read_exact(chunk).map_err(|e| e.to_string())?;
    }
    if source.read(&mut [0u8; 1]).map_err(|e| e.to_string())? != 0 {
        return Ok(None);
    }
    let Some(parsed) = crate::sevenz::parse_memory_archive(&data, &|| ctl.check())? else {
        return Ok(None);
    };
    if parsed.archive.entries.len() != entries.len() {
        return Ok(None);
    }
    let expected = entries
        .iter()
        .enumerate()
        .map(|(i, e)| Ok((path_key(&validate_name(&e.name)?), i)))
        .collect::<Result<std::collections::HashMap<_, _>, String>>()?;
    let mut seen = vec![false; entries.len()];
    let mut names = Vec::new();
    for member in &parsed.archive.entries {
        ctl.check()?;
        let key = path_key(&validate_name(&member.name)?);
        let Some(&index) = expected.get(&key) else {
            return Ok(None);
        };
        let entry = &entries[index];
        let kind = (member.attrs >> 16) & 0xf000;
        if std::mem::replace(&mut seen[index], true)
            || member.is_dir != entry.is_dir
            || member.size != entry.size
            || member.attrs & 0x400 != 0
            || !matches!(kind, 0 | 0x4000 | 0x8000)
            || (kind == 0x4000 && !entry.is_dir)
            || (kind == 0x8000 && entry.is_dir)
            || (entry.size != 0 && member.crc != u32::from_str_radix(&entry.crc, 16).ok())
            || (entry.size != 0 && member.crc.is_none())
        {
            return Ok(None);
        }
        names.push(index);
    }
    if seen.contains(&false) {
        return Ok(None);
    }
    Ok(Some(SevenMemoryPlan { data, parsed, order: names }))
}

fn decode_memory_sevenz(
    source: Option<File>,
    entries: &[Entry],
    ctl: &JobControl,
) -> Result<Option<MemoryFiles>, String> {
    let Some(SevenMemoryPlan { data, parsed, order }) = prepare_memory_sevenz(source, entries, ctl)? else {
        return Ok(None);
    };
    ctl.set(
        "decoding",
        None,
        "Verifying complete solid archive in bounded memory",
    );
    let bytes = Arc::new(parsed.decode(&data, &|| ctl.check())?);
    if bytes.capacity() as u64 > MEMORY_ZIP_LIMIT {
        return Err("7z memory capacity budget exceeded".into());
    }
    let mut output = MemoryFiles::with_capacity(entries.len());
    for (index, member) in order.into_iter().zip(&parsed.archive.entries) {
        ctl.check()?;
        let start = usize::try_from(member.offset_in_stream).map_err(|_| "7z offset overflow")?;
        let end = start
            .checked_add(member.size as usize)
            .ok_or("7z range overflow")?;
        let chunk = bytes
            .get(start..end)
            .ok_or("7z entry exceeds decoded stream")?;
        let entry = &entries[index];
        let crc = crc32fast::hash(chunk);
        if member.crc.is_some_and(|want| crc != want)
            || u32::from_str_radix(&entry.crc, 16)
                .ok()
                .is_some_and(|want| crc != want)
        {
            return Err("7z entry CRC mismatch".into());
        }
        if !entry.is_dir {
            output.insert(
                path_key(&validate_name(&entry.name)?),
                MemoryChunk::Shared {
                    bytes: bytes.clone(),
                    start,
                    end,
                },
            );
        }
    }
    ctl.check()?;
    Ok(Some(output))
}
#[derive(Clone, Copy)]
enum StagedContents<'a> {
    Disk(&'a Path),
    Memory(&'a MemoryFiles),
}
impl StagedContents<'_> {
    fn write_to(
        self,
        relative: &Path,
        output: &mut File,
        buffer: &mut Vec<u8>,
        size_hint: Option<u64>,
        running: impl Fn() -> Result<bool, String>,
    ) -> Result<bool, String> {
        use std::io::Write;
        const MAX_CHUNK: usize = 1024 * 1024;
        match self {
            Self::Memory(files) => {
                let content = files.get(&path_key(relative)).ok_or("verified memory entry missing")?;
                for chunk in content.decoded()?.chunks(MAX_CHUNK) {
                    if !running()? { return Ok(false); }
                    output.write_all(chunk).map_err(|err| err.to_string())?;
                }
            }
            Self::Disk(root) => {
                let mut source = File::open(root.join(relative)).map_err(|err| err.to_string())?;
                let chunk = size_hint.unwrap_or(MAX_CHUNK as u64).clamp(4096, MAX_CHUNK as u64) as usize;
                if buffer.len() < chunk { buffer.resize(chunk, 0); }
                loop {
                    if !running()? { return Ok(false); }
                    let n = source.read(&mut buffer[..chunk]).map_err(|err| err.to_string())?;
                    if n == 0 { break; }
                    output.write_all(&buffer[..n]).map_err(|err| err.to_string())?;
                }
            }
        }
        Ok(true)
    }
}

fn output_parent_conflict(path: &Path) -> String {
    format!("destination conflict: output parent is a file: {}", path.display())
}

fn preflight_output_targets(
    entries: &[&Entry],
    dest: &Path,
    overwrite: &str,
    output_guards: &mut CheckedDirectories,
) -> Result<(), String> {
    for e in entries {
        let target = dest.join(validate_name(&e.name)?);
        output_guards.check(&target)?;
        if target.exists() {
            let conflict = match (e.is_dir, overwrite) {
                (true, _) => !target.is_dir(),
                (false, "rename" | "skip") => false,
                (false, "error") => true,
                (false, _) => target.is_dir(),
            };
            if conflict {
                return Err(format!("destination conflict: {}", target.display()));
            }
        }
        for parent in target.ancestors().skip(1) {
            if !output_guards.pinned(parent) && parent.exists() && !parent.is_dir() {
                return Err(output_parent_conflict(parent));
            }
        }
    }
    Ok(())
}
#[derive(Default)]
pub(crate) struct PublicationJournal {
    #[cfg(windows)]
    files: Mutex<std::collections::VecDeque<crate::private_stage::OutputReceipt>>,
}
impl PublicationJournal {
    #[cfg(windows)]
    pub(crate) fn record(&self,receipt:crate::private_stage::OutputReceipt){
        self.files.lock().unwrap_or_else(|p|p.into_inner()).push_back(receipt);
    }
    #[cfg(nana_selected_worker)]
    fn retain_latest(&self, limit: usize) -> bool {
        // Pop in FIFO order, but never close the last exclusive file handle
        // while blocking the other publishers from recording their receipts.
        let expired = {
            let mut files = self.files.lock().unwrap_or_else(|p| p.into_inner());
            if files.len() > limit { files.pop_front() } else { None }
        };
        expired.is_some()
    }
    #[cfg(test)]
    pub(crate) fn rollback_for_output_test(&self)->Vec<String>{self.rollback()}
    fn rollback(&self)->Vec<String>{
        let mut errors=Vec::new();
        #[cfg(windows)]
        for file in self.files.lock().unwrap_or_else(|p|p.into_inner()).drain(..).rev(){
            if let Err(error)=file.remove(){errors.push(error);}
        }
        errors
    }
}

#[cfg(test)]
thread_local! { static BEFORE_VERIFIED_MEMORY_CLAIM: std::cell::RefCell<Option<Box<dyn FnOnce()>>> = const {std::cell::RefCell::new(None)}; }
#[cfg(test)]
thread_local! {
    static FORCE_SELECTED_TRANSACTION_FALLBACK: std::cell::Cell<bool> = const {std::cell::Cell::new(false)};
    static BEFORE_SELECTED_DIRECTORY_CLAIM: std::cell::RefCell<Option<Box<dyn FnOnce()>>> = const {std::cell::RefCell::new(None)};
}
fn extract_raw_with_selection(
    path: &str,
    dest: &str,
    opts: &EngineOptions,
    allow_unencrypted_projection: bool,
) -> Result<usize, String> {
    extract_raw_to(path, opts, allow_unencrypted_projection, None, |_| absolute(dest))
}

#[cfg(all(windows, target_pointer_width = "64"))]
fn ensure_archive_space(
    destination: &Path, selected: &[&Entry], stage: Option<(&Path, &[Entry])>, reserve: u64,
) -> Result<(), String> {
    #[cfg(windows)]
    fn volume(path: &Path) -> Option<u32> {
        use std::os::windows::fs::OpenOptionsExt;
        let handle = File::options().access_mode(0x80).share_mode(7).custom_flags(0x02000000)
            .open(path).ok()?;
        directory_identity(&handle).ok().map(|(serial, _)| serial)
    }
    let bytes = |total: u64, entry: &Entry| {
        total.checked_add(if entry.is_dir { 0 } else if entry.size_known { entry.size } else { 65536 })
            .ok_or_else(|| "空间需求溢出".to_owned())
    };
    let output = selected.iter().try_fold(reserve, |total, entry| bytes(total, entry))?;
    let mut needed = output;
    if let Some((path, entries)) = stage {
        let decoded = entries.iter().try_fold(0, bytes)?;
        let same_volume = volume(destination).zip(volume(path)).map(|(left, right)| left == right);
        if same_volume != Some(true) && !has_stage_space(path, decoded) {
            return Err("解码暂存磁盘空间不足，请释放空间后重试".into());
        }
        if same_volume != Some(false) {
            needed = needed.checked_add(decoded).ok_or("空间需求溢出")?;
        }
    }
    if !has_stage_space(destination, needed) {
        return Err(RECOVERY_SPACE_HINT.into());
    }
    Ok(())
}

#[cfg(not(all(windows, target_pointer_width = "64")))]
fn ensure_archive_space(
    _destination: &Path, _selected: &[&Entry], _stage: Option<(&Path, &[Entry])>, _reserve: u64,
) -> Result<(), String> { Ok(()) }

fn extract_raw_to(
    path: &str,
    opts: &EngineOptions,
    allow_unencrypted_projection: bool,
    recovery_reserve: Option<u64>,
    destination: impl FnOnce(&[Entry]) -> Result<PathBuf, String>,
) -> Result<usize, String> {
    let _extraction_timer = PhaseTimer::new("extract-engine-total");
    #[cfg(windows)]
    let _reuse_scope=opts.verification_capture.as_ref().map(verification_lease::Capture::scope);
    let policy = crate::machine_policy::scope();
    let ctl = control(opts);
    ctl.check()?;
    // Keep both the source and its directory namespace fixed from the typed
    // listing/format guard through decoding and publication.
    // A selected compressed TAR can produce the inventory and an isolated
    // projection in one pass. A late unsupported header drops that entire
    // stage before the original, format-aware decoder is invoked. Deep
    // recovery must plan disk use before decoding and keeps its own route.
    let (_outer_source, fallback);
    let mut tar = None;
    let path = if !opts.selected.is_empty() && recovery_reserve.is_none() && compound_tar(path) {
        _outer_source = crate::engine_stream::pin(&absolute(path)?)?;
        tar = compressed_tar::project(path, opts)?;
        if tar.is_some() { path } else {
            fallback = unpack_tar(path, opts)?;
            fallback.1.as_str()
        }
    } else { path };
    let tar_streamed = tar.is_some();
    let source_path = absolute(path)?;
    let mut source_guard = crate::engine_stream::pin(&source_path)?;
    #[cfg(nana_selected_worker)]
    let stored_rar = if !tar_streamed && opts.verification_reuse.is_none() {
        rar15_stored::Plan::prepare(&source_path, &mut source_guard, opts, &ctl)?
    } else { None };
    #[cfg(windows)]
    let _volume_guards = crate::engine_stream::pin_numbered_7z_parts(&source_path)?;
    let mut memory_source = if policy.restricted() { None } else { memory_archive_source(path, opts) };
    let mut selected_source = if !policy.restricted() && !opts.selected.is_empty()
        && Path::new(path)
            .extension()
            .is_some_and(|s| s.eq_ignore_ascii_case("zip"))
    {
        locked_archive_source(path, opts, u32::MAX as u64 - 1)
    } else {
        None
    };
    #[cfg(nana_selected_worker)]
    let direct_allowed = !tar_streamed && stored_rar.is_none() && _volume_guards.is_empty()
        && opts.verification_reuse.as_ref().is_none_or(|proof| proof.is_zip())
        && crate::stream_formats::raw_format(path).is_none();
    #[cfg(nana_selected_worker)]
    let direct = if direct_allowed && (opts.codepage.is_none() || opts.zip_salvage) {
        selected_worker::direct_worker::prepare(&source_path, &mut source_guard, opts, &ctl)?
    } else { None };
    #[cfg(nana_selected_worker)]
    let prefetched = if !tar_streamed && stored_rar.is_none() && direct.is_none() && _volume_guards.is_empty() {selected_worker::full_worker::prepare(path,&source_guard,opts,&ctl)?}else{None};
    #[cfg(nana_selected_worker)]
    if opts.zip_salvage && !direct.as_ref().is_some_and(|(_, worker)| worker.is_zip()) {
        return Err("此 ZIP 无法安全地单独校验选中项".into());
    }
    let mut inventory = || match &mut tar {
        Some(projected) => Ok((std::mem::take(&mut projected.entries), PayloadSource::Engine)),
        None => list_raw_with_source(path, opts, &mut source_guard),
    };
    #[cfg(nana_selected_worker)]
    let (all_entries,mut payload_source,mut full_worker,mut direct_worker)=match (direct,prefetched) {
        (Some((entries,pending)), _) => (entries,PayloadSource::Engine,None,Some(pending)),
        (None, Some((entries,pending))) => (entries,PayloadSource::Engine,pending,None),
        (None, None) => {
            let listed = inventory();
            // Ordinary legacy ZIPs keep their existing path. Only re-open
            // through the ordinal worker if path-only extraction is ambiguous.
            let needs_ordinals = direct_allowed && opts.codepage.is_some() && match &listed {
                Err(error) => zip_projection::collision_error(error),
                Ok((entries, _)) => zip_projection::file_parent(entries),
            };
            if needs_ordinals {
                source_guard.rewind().map_err(|e| e.to_string())?;
                let claim = selected_worker::direct_worker::prepare(&source_path, &mut source_guard, opts, &ctl)?;
                let (entries, worker) = claim.filter(|(_, p)| p.is_zip() && !p.conflicts.is_empty())
                    .ok_or("duplicate or case-colliding archive names: no verified ZIP member mapping")?;
                (entries, PayloadSource::Engine, None, Some(worker))
            } else {
                let (entries, payload) = listed?;
                (entries, payload, None, None)
            }
        },
    };
    #[cfg(not(nana_selected_worker))]
    let (all_entries, payload_source) = inventory()?;
    #[cfg(nana_selected_worker)]
    if let Some(plan) = &stored_rar { plan.verify_manifest(&all_entries)?; }
    let rar = has_rar_signature(&mut source_guard);
    ctl.set("preparing-extraction", None, "");
    #[cfg(windows)]
    if let Some(source) = memory_source.as_ref() {
        let same = memory_archive_source(path, opts).is_some_and(|current| {
            directory_identity(source)
                .ok()
                .zip(directory_identity(&current).ok())
                .is_some_and(|(before, after)| before == after)
        });
        if !same {
            memory_source = None;
        }
    }
    #[cfg(windows)]
    if let Some(source) = selected_source.as_ref() {
        let same = locked_archive_source(path, opts, u32::MAX as u64 - 1).is_some_and(|current| {
            directory_identity(source)
                .ok()
                .zip(directory_identity(&current).ok())
                .is_some_and(|(before, after)| before == after)
        });
        if !same {
            selected_source = None;
        }
    }
    let expected = {
        let _timer = PhaseTimer::new("extract-expected-tree");
        expected_tree(&all_entries)?
    };
    let selection_timer = PhaseTimer::new("extract-selection-plan");
    let selection = Selection::new(&opts.selected);
    selection.ensure_complete(&all_entries)?;
    let dest = destination(&all_entries)?;
    let entries: Vec<_> = all_entries
        .iter()
        .filter(|e| selection.contains_entry(e))
        .collect();
    if !opts.selected.is_empty() && entries.is_empty() {
        return Err("selected archive entries were not found".into());
    }
    // An opted-in selection can read public members without credentials when an
    // unrelated member is encrypted. Names for the whole archive remain validated.
    let unencrypted_projection = allow_unencrypted_projection
        && !opts.selected.is_empty()
        && all_entries.iter().any(|entry| entry.encrypted)
        && entries.iter().all(|entry| !entry.encrypted);
    #[cfg(nana_selected_worker)]
    if unencrypted_projection {
        drop(full_worker.take());
    }
    if let Some(inventory) = &opts.extraction_inventory {
        let files = all_entries.iter().filter(|entry| !entry.is_dir).count();
        let root = usize::from(matches!(payload_source, PayloadSource::EngineWithRoot));
        let _ = inventory.set(ExtractionInventory {
            entries: all_entries.len() + root,
            files,
            application_container: deep_extract::application_container(&all_entries),
        });
    }
    // Win32 normalizes ordinary drive paths before filesystem access. Use one
    // spelling for the guarded namespace as well, including CLI slash paths.
    #[cfg(nana_selected_worker)]
    let dest = if matches!(dest.components().next(), Some(std::path::Component::Prefix(prefix)) if matches!(prefix.kind(), std::path::Prefix::Disk(_))) {
        std::path::absolute(dest).map_err(|e| e.to_string())?
    } else { dest };
    // Declaration order releases all output locks before TempDir cleanup, also
    // on early errors (the output may share TEMP ancestors).
    let _tar_parents;
    let mut stage;
    let mut output_guards = CheckedDirectories::default();
    drop(selection_timer);
    {
        let _timer = PhaseTimer::new("extract-output-check");
        output_guards.check(&dest)?;
    }
    #[cfg(nana_selected_worker)]
    if let Some(mut pending) = direct_worker.take() {
        // A ZIP selection must stay private until every decoder has finished,
        // even for a new directory or more than one rollback window of files.
        let projected_zip = !pending.conflicts.is_empty();
        if projected_zip && (opts.overwrite == "overwrite"
            || (opts.selected.is_empty() && opts.overwrite != "rename")) {
            return Err("ZIP member name conflicts: choose rename to keep numbered copies".into());
        }
        if !unencrypted_projection && !projected_zip && !(pending.is_zip() && !opts.selected.is_empty()) {
            let claim = {
                let _timer = PhaseTimer::new("direct-extract-destination");
                selected_worker::direct_worker::eligible_destination(&dest, &entries, &mut output_guards, &ctl)?
            };
            if let Some(claim) = claim {
                if let Some(reserve) = recovery_reserve {
                    ensure_archive_space(&dest, &entries, None, reserve)?;
                }
                return pending.extract(&all_entries, &dest, claim, opts, &mut output_guards, &ctl);
            }
        }
        if rar {
            let volumes = std::mem::take(&mut pending.volumes).into_iter().map(|(_, pin)| pin).collect();
            payload_source = PayloadSource::Rar { _volumes: volumes };
        } else if !unencrypted_projection && (!opts.selected.is_empty() || projected_zip) {
            // A destination conflict changes publication, not the decoder.
            // Keep the pinned worker and its exact, already validated indices.
            direct_worker = Some(pending);
            memory_source = None;
            selected_source = None;
        }
    }
    // With no members there is no per-entry destination check below. An
    // existing regular file must not be reported as a successful output folder.
    if all_entries.is_empty() {
        match fs::symlink_metadata(&dest) {
            Ok(metadata) if !metadata.is_dir() => return Err("output destination is not a directory".into()),
            Ok(_) => (),
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => (),
            Err(error) => return Err(error.to_string()),
        }
    }
    #[cfg(all(windows, target_pointer_width = "64"))]
    let selected_zip_candidate = !unencrypted_projection && matches!(payload_source, PayloadSource::Engine)
        && !opts.selected.is_empty() && selected_source.is_some()
        && memory_source.is_some() && entries.iter().filter(|e| !e.is_dir).nth(127).is_some()
        // The shared filesystem publisher uses at most four workers.
        && opts.threads.is_none_or(|limit| limit >= 4) && using_process_token();
    #[cfg(not(all(windows, target_pointer_width = "64")))]
    let selected_zip_candidate = false;
    // Record absence before any output can be created. A later competitor
    // must fail the atomic claim, never turn this into an existing-root job.
    let initially_absent_destination = !dest.try_exists().map_err(|e| e.to_string())?
        && dest.parent().is_some_and(Path::is_dir);
    if opts.zip_salvage && (!initially_absent_destination || expected.len() > 65_536) {
        return Err("抢救选中项需要一个尚不存在的新目录，最多支持 65,536 个路径".into());
    }
    let defer_preflight = (opts.selected.is_empty() || selected_zip_candidate || opts.zip_salvage)
        && initially_absent_destination;
    if !defer_preflight {
        preflight_output_targets(&entries, &dest, &opts.overwrite, &mut output_guards)?;
    }
    ctl.check()?;
    #[cfg(nana_selected_worker)]
    let stage_selection = direct_worker.is_some();
    #[cfg(nana_selected_worker)]
    let zip_proof_eligible = direct_worker.as_ref().is_some_and(|p| p.is_zip() && p.conflicts.is_empty())
        && !opts.zip_salvage && !opts.selected.is_empty() && opts.threads.is_none()
        && opts.password.is_none() && opts.codepage.is_none() && opts.reviewed_archive.is_some()
        && source_path.extension().is_some_and(|ext| ext.eq_ignore_ascii_case("zip"))
        && all_entries.iter().all(|entry| !entry.encrypted && (entry.is_dir || !entry.crc.is_empty()))
        && all_entries.iter().map(|entry| entry.size).sum::<u64>() >= 16 * 1024 * 1024;
    #[cfg(not(nana_selected_worker))]
    let zip_proof_eligible = false;
    #[cfg(not(nana_selected_worker))]
    let stage_selection = false;
    let mut skipped_before_decode = HashSet::new();
    if stage_selection && opts.overwrite == "skip" {
        for entry in &entries {
            ctl.check()?;
            if !entry.is_dir && dest.join(validate_name(&entry.name)?).try_exists().map_err(|e| e.to_string())? {
                skipped_before_decode.insert(entry.name.as_str());
            }
        }
    }
    let official_zeal = matches!(payload_source, PayloadSource::OfficialZeal);
    let gzip = matches!(payload_source, PayloadSource::Gzip);
    // Prefer the existing fully verified bounded memory representation for a
    // complete small archive. Unsupported layouts keep their original decoder.
    let memory_attempted = matches!(payload_source, PayloadSource::Engine)
        && opts.selected.is_empty() && defer_preflight && memory_source.is_some()
        && all_entries.iter().all(|entry| entry.size_known);
    let verified_memory = if memory_attempted {
        let _timer = PhaseTimer::new("verify-memory-total");
        let source=memory_source.as_ref().map(File::try_clone).transpose().map_err(|e|e.to_string())?;
        let memory=if Path::new(path).extension().is_some_and(|s|s.eq_ignore_ascii_case("7z")) {
            decode_memory_sevenz(source,&all_entries,&ctl)?
        } else { decode_memory_zip(source,&all_entries,opts,&ctl)? };
        // A cloned Windows file shares its cursor. Compatibility qualification
        // must still start at byte zero after an unsupported memory layout.
        if let Some(source)=memory_source.as_mut() {source.rewind().map_err(|e|e.to_string())?;}
        memory
    } else {None};
    #[cfg(nana_selected_worker)]
    let pending_full = full_worker.is_some();
    #[cfg(not(nana_selected_worker))]
    let pending_full = false;
    let (mut bounded_plan, queued_transaction) = if !pending_full && matches!(payload_source, PayloadSource::Engine)
        && opts.selected.is_empty() && defer_preflight && expected.len() <= 65_536 && verified_memory.is_none()
    {
        bounded_archive_stage::plan_transaction(path, &dest, memory_source.as_mut(), &all_entries, &ctl, &mut output_guards)?
            .map_or((None, None), |(plan, transaction)| (Some(plan), Some(transaction)))
    } else {
        (None, None)
    };
    let memory = if matches!(payload_source, PayloadSource::VerifiedEmptyZip) { Some(MemoryFiles::new()) }
    else if verified_memory.is_some() {verified_memory} else if bounded_plan.is_some() || memory_attempted { None } else if let PayloadSource::VerifiedZeal(files) = payload_source {
        Some(files)
    } else if Path::new(path)
        .extension()
        .is_some_and(|s| s.eq_ignore_ascii_case("7z"))
    {
        decode_memory_sevenz(memory_source, &all_entries, &ctl)?
    } else {
        decode_memory_zip(memory_source, &all_entries, opts, &ctl)?
    };
    #[cfg(nana_selected_worker)]
    if memory.is_some() {drop(full_worker.take());}
    #[cfg(nana_selected_worker)]
    let split_plan = if !unencrypted_projection && !policy.restricted() && !opts.selected.is_empty() && !_volume_guards.is_empty() {
        selected_worker::plan(path, &source_guard, &_volume_guards, &all_entries, opts)?
    } else { None };
    #[cfg(nana_selected_worker)]
    let plan_selection = split_plan.is_some() && using_process_token();
    #[cfg(not(nana_selected_worker))]
    let plan_selection = false;
    let selected_directory_claim = plan_selection && initially_absent_destination
        && expected.len() <= 65_536;
    #[cfg(test)]
    let skip_selected_transaction = plan_selection && FORCE_SELECTED_TRANSACTION_FALLBACK.with(|flag| flag.replace(false));
    #[cfg(not(test))]
    let skip_selected_transaction = false;
    // Only decode_memory_zip has read every member to EOF and retained exactly
    // the selected file bytes. A fallback decoder may still produce the whole tree.
    let memory_selection = selected_zip_candidate && defer_preflight && memory.is_some();
    let projected = (plan_selection || memory_selection || unencrypted_projection || stage_selection).then(|| {
        entries.iter().filter(|entry| !skipped_before_decode.contains(entry.name.as_str()))
            .map(|e| (*e).clone()).collect::<Vec<_>>()
    });
    let safe_projection = opts.selected.is_empty() || projected.is_some();
    // A selected stage may be committed only after the isolated worker verifies
    // the entire fixed archive family and confirms that it wrote this projection.
    let mut transaction = if tar_streamed || (memory_attempted && memory.is_some()) { None }
    else if queued_transaction.is_some() { queued_transaction } else if expected.len() <= 65_536 && !skip_selected_transaction {
        new_directory_stage(path, &dest, safe_projection, &mut output_guards,
            projected.as_deref().unwrap_or(&all_entries), projected.is_some() || memory.is_some())?
    } else {
        None
    };
    if PhaseTimer::enabled() && !opts.selected.is_empty() {
        eprintln!("OA_SELECTED_PUBLISH bounded={} deferred={} memory={} transaction={}", selected_zip_candidate, defer_preflight, memory.is_some(), transaction.is_some());
    }
    // Small-file parallel publication keeps its established route. Large serial
    // output can move verified files from an atomic private stage on this volume.
    let serial_publication = !(opts.overwrite == "error"
        && opts.selected.is_empty()
        && entries.iter().filter(|e| !e.is_dir).count() >= 128
        && entries.iter().all(|e| e.is_dir || e.size <= 8 * 1024 * 1024));
    let mut file_publication_stage = false;
    let mut target_volume_stage = false;
    let mut tar_guards = None;
    stage = if let Some(projected) = tar {
        _tar_parents = projected.parents;
        tar_guards = Some(projected.guards);
        Some(projected.stage)
    } else if let Some(transaction) = transaction.as_mut() {
        transaction.stage.take()
    } else if memory.is_none() {
        let preferred = if serial_publication {
            new_file_publication_stage(path, &dest, safe_projection, projected.as_deref().unwrap_or(&all_entries), &mut output_guards)?
        } else { None };
        file_publication_stage = preferred.is_some();
        Some(match preferred {
            Some(stage) => stage,
            None => {
                let preferred = if rar {
                    new_rar_destination_stage(&dest, &all_entries, &mut output_guards)?
                } else {
                    None
                };
                target_volume_stage = preferred.is_some();
                match preferred {
                    Some(stage) => stage,
                    None => new_fallback_stage(&std::env::temp_dir(), &mut output_guards)?,
                }
            }
        })
    } else {
        None
    };
    // Counts exist only for the explicit diagnostic run; formal timing keeps
    // profiling disabled. Never include paths, archive names or passwords.
    let mut publication_receipt = (file_publication_stage && PhaseTimer::enabled()).then(|| [0usize; 2]);
    // This exact full-memory route must atomically create an absent root below.
    // Preflighting every nonexistent descendant cannot establish additional
    // safety: collisions/links are checked at claim and again at each publication.
    let verified_memory_claim = cfg!(windows) && memory_attempted && memory.is_some()
        && defer_preflight && opts.selected.is_empty() && expected.len() <= 65_536;
    if defer_preflight && transaction.is_none() && !verified_memory_claim {
        let _timer=PhaseTimer::new("deferred-target-preflight");
        preflight_output_targets(&entries, &dest, &opts.overwrite, &mut output_guards)?;
    }
    let mut stage_guards = if tar_streamed { tar_guards } else { stage
        .as_ref()
        .map(|s| s.guards(transaction.as_ref().map(|t| &t.root)))
        .transpose()? };
    if let Some(reserve) = recovery_reserve {
        let staged = stage.as_ref().map(|stage| {
            (stage.path(), projected.as_deref().unwrap_or(&all_entries))
        });
        ensure_archive_space(&dest, &entries, staged, reserve)?;
    }
    #[cfg(nana_selected_worker)]
    let split_streamed = if let Some(plan) = split_plan {
        let root = stage.as_ref().ok_or("selected worker stage unavailable")?.path();
        let guards = stage_guards.as_mut().ok_or("missing selected worker stage guards")?;
        guards.check(root)?;
        ctl.set("decoding", None, if opts.zip_salvage { "仅校验抢救的选中项" } else { "Verifying all archive entries" });
        selected_worker::decode(plan, &source_guard, &_volume_guards, &all_entries, opts, root, guards, &ctl)?
    } else { false };
    #[cfg(not(nana_selected_worker))]
    let split_streamed = false;
    if plan_selection && !split_streamed && (transaction.is_some() || file_publication_stage) {
        // Unsupported native layouts return false only before granting outputs.
        // The general decoder can write the entire archive, so discard the
        // smaller reservation and use its original private TEMP stage.
        drop(stage_guards.take());
        drop(transaction.take());
        drop(stage.take());
        file_publication_stage = false;
        publication_receipt = None;
        let fallback = new_fallback_stage(&std::env::temp_dir(), &mut output_guards)?;
        if let Some(reserve) = recovery_reserve {
            ensure_archive_space(&dest, &entries, Some((fallback.path(), &all_entries)), reserve)?;
        }
        stage_guards = Some(fallback.guards(None)?);
        stage = Some(fallback);
    }
    #[cfg(nana_selected_worker)]
    if let Some(pending) = direct_worker {
        let root = stage.as_ref().ok_or("selected stage unavailable")?.path();
        let guards = stage_guards.as_mut().ok_or("missing selection stage guards")?;
        guards.check(root)?;
        let mask = all_entries.iter().map(|entry| {
            selection.contains_entry(entry) && !skipped_before_decode.contains(entry.name.as_str())
        }).collect();
        let target = selected_worker::direct_worker::Destination::Stage(mask);
        ctl.set("decoding", None, if opts.zip_salvage { "仅校验抢救的选中项" } else { "Verifying all archive entries" });
        let count = pending.extract(&all_entries, root, target, opts, guards, &ctl)?;
        if PhaseTimer::enabled() {
            eprintln!("OA_SELECTED_STAGE files={count} skipped={} total={}", skipped_before_decode.len(), all_entries.len());
        }
    }
    let verified_projection = split_streamed || memory_selection || unencrypted_projection || stage_selection;
    let staged_entries = projected.as_deref().filter(|_| verified_projection).unwrap_or(&all_entries);
    if let Some(stage) = &stage {
        let stage_guards = stage_guards.as_mut().unwrap();
        stage_guards.check(stage.path())?;
        if !split_streamed && !tar_streamed && !stage_selection {
            let message = match (rar, target_volume_stage) {
                (true, true) => "Decoding RAR into temporary storage on the output volume",
                (true, false) => "Decoding RAR into the system temporary directory",
                (false, _) => "Decoding archive into temporary storage",
            };
            ctl.set("decoding", None, message);
        }
        #[cfg(nana_selected_worker)]
        let full_streamed = if let Some(pending)=full_worker.take() {pending.decode(&all_entries,opts,stage.path(),stage_guards,&ctl)?;true}else{false};
        #[cfg(not(nana_selected_worker))]
        let full_streamed = false;
        #[cfg(nana_selected_worker)]
        let stored_rar_streamed = if let Some(plan) = &stored_rar {
            plan.stage(&source_guard, &entries, stage.path(), stage_guards, &ctl)?;
            true
        } else { false };
        #[cfg(not(nana_selected_worker))]
        let stored_rar_streamed = false;
        let streamed = stage_selection || tar_streamed || stored_rar_streamed || full_streamed || split_streamed || (!unencrypted_projection && memory.is_none() && decode_selected_zip(
            selected_source.take(),
            &all_entries,
            opts,
            stage.path(),
            stage_guards,
            &ctl,
        )?);
        let mut selected_tar_stage = false;
        if let Some(plan) = bounded_plan.take() {
            plan.decode(&all_entries, stage.path(), stage_guards, &ctl, opts.threads)?;
        } else if let Some(files) = &memory {
            stage_verified_memory(files, staged_entries, stage.path(), stage_guards, &ctl, opts.threads)?;
        } else if !streamed {
            let mut public_options;
            let opts = if unencrypted_projection {
                public_options = opts.clone();
                public_options.password = None;
                &public_options
            } else {
                opts
            };
            let mut args = base("x", opts)?;
            if gzip { args.push("-tgzip".into()); }
            if official_zeal {
                args.push("-tZealFS".into());
            }
            if let Some(format) = crate::stream_formats::raw_format(path) {
                args.push(format!("-t{format}"));
            }
            // The TAR parser has no solid codec context. Verify the whole
            // container in the engine, then ask it to materialize exact names.
            let tar_selection = !opts.selected.is_empty() && !unencrypted_projection
                && Path::new(path).extension().is_some_and(|ext| ext.eq_ignore_ascii_case("tar"))
                && compressed_tar::has_ustar_header(&source_guard)?;
            if tar_selection {
                let mut verify = base("t", opts)?;
                verify.extend(["-ttar".into(), "--".into(), absolute(path)?.display().to_string()]);
                run_staged_decode(&verify, opts, None, false, None)?;
                args.push("-ttar".into());
                selected_tar_stage = true;
            }
            if unencrypted_projection || tar_selection {
                use std::io::Write;
                let mut list = tempfile::NamedTempFile::new().map_err(|error| error.to_string())?;
                for entry in &entries {
                    if entry.name.contains(['\r', '\n', '\0']) {
                        return Err("archive name cannot be represented in a selection list".into());
                    }
                    writeln!(list, "{}", entry.name.trim_end_matches(['/', '\\']))
                        .map_err(|error| error.to_string())?;
                }
                let list_path = list.into_temp_path();
                args.extend([
                    "-scsUTF-8".into(),
                    "-ssc".into(),
                    format!("-i@{}", list_path.display()),
                    format!("-o{}", stage.path().display()),
                    "--".into(),
                    absolute(path)?.display().to_string(),
                ]);
                run_staged_decode(&args, opts, None, official_zeal, None)?;
            } else if all_entries.len() == 1 && !all_entries[0].is_dir {
                // Raw compressors may synthesize different disk and listing names.
                // One stdout decode is unambiguous and retains the advertised name.
                let target = stage.path().join(validate_name(&all_entries[0].name)?);
                args.extend([
                    "-so".into(),
                    "--".into(),
                    absolute(path)?.display().to_string(),
                ]);
                let mut output = create_staged_output(&target, stage_guards)?;
                let native = if let Some(format) = crate::stream_formats::raw_format(path) {
                    crate::engine_stream::validate_frame_bounds(&absolute(path)?, format, opts)?;
                    crate::engine_stream::decode_native(&absolute(path)?, format, opts, None, &mut |bytes| {
                        std::io::Write::write_all(&mut output, bytes).map_err(|e|e.to_string())
                    })?
                } else { false };
                if !native {
                    let entry = &all_entries[0];
                    run_staged_decode(
                        &args, opts, Some(output), official_zeal, entry.size_known.then_some(entry.size),
                    )?;
                }
            } else {
                args.extend([
                    format!("-o{}", stage.path().display()),
                    "--".into(),
                    absolute(path)?.display().to_string(),
                ]);
                run_staged_decode(&args, opts, None, official_zeal, None)?;
            }
        }
        ctl.set("verifying-stage", None, "");
        let mut staged_expected = if verified_projection && projected.is_some() {
            std::borrow::Cow::Owned(expected_tree(staged_entries)?)
        } else if streamed || selected_tar_stage {
            std::borrow::Cow::Owned(expected_tree(&entries.iter().map(|e| (*e).clone()).collect::<Vec<_>>())?)
        } else {
            std::borrow::Cow::Borrowed(&expected)
        };
        if gzip || crate::stream_formats::raw_format(path).is_some() {
            // Raw handlers may not know the decoded length before their single
            // checked decode. Resolve only those entries from the private stage;
            // ordinary archive size checks retain their declared expectations.
            for entry in all_entries.iter().filter(|entry| !entry.size_known) {
                let relative = validate_name(&entry.name)?;
                let target = stage.path().join(&relative);
                stage_guards.check(&target)?;
                let metadata = fs::symlink_metadata(&target).map_err(|error| error.to_string())?;
                if !metadata.is_file() || metadata.file_type().is_symlink() {
                    return Err("invalid decoded raw stream".into());
                }
                staged_expected.to_mut().get_mut(&path_key(&relative)).ok_or("raw stream missing from manifest")?.1 = metadata.len();
            }
        }
        verify_stage_with_metadata(
            stage.path(),
            &staged_expected,
            &ctl,
            stage_guards,
            (transaction.is_some() || file_publication_stage).then_some(staged_entries),
            if transaction.is_some() || file_publication_stage { opts.zone_identifier.as_ref() } else { None },
        )?;
    }
    // A private decoder stage is optional. The verified output contract must
    // also hold on ordinary staging and memory routes, including short paths.
    #[cfg(windows)]
    let claim_destination = transaction.is_some() || (defer_preflight && expected.len() <= 65_536)
        || (selected_directory_claim && split_streamed);
    #[cfg(not(windows))]
    let claim_destination = transaction.is_some();
    let journal=claim_destination.then(PublicationJournal::default);
    #[cfg(test)]
    if verified_memory_claim { BEFORE_VERIFIED_MEMORY_CLAIM.with(|hook| {
        if let Some(run)=hook.borrow_mut().take() {run();}
    }); }
    #[cfg(test)]
    if selected_directory_claim && split_streamed { BEFORE_SELECTED_DIRECTORY_CLAIM.with(|hook| {
        if let Some(run)=hook.borrow_mut().take() {run();}
    }); }
    let mut committed_files = 0usize;
    let publication=(|| -> Result<usize,String> {
    ctl.set("preparing-publication", None, "");
    policy.validate_output()?;
    #[cfg(windows)]
    if let Some(expected) = &opts.publication_conflicts {
        #[cfg(test)]
        operation_preview::BEFORE_REVIEWED_PUBLICATION.with(|hook| {
            if let Some(change) = hook.borrow_mut().take() { change(); }
        });
        let actual = operation_preview::conflict_inventory(&dest, &all_entries, opts)?;
        if &actual.destination_revision != expected { return Err(operation_preview::STALE_CONFLICTS.into()); }
    }
    // A skipped file that disappeared during verification has no staged
    // payload. Never turn its previous skip decision into an implicit write.
    for name in &skipped_before_decode {
        ctl.check()?;
        let target = dest.join(validate_name(name)?);
        output_guards.check(&target)?;
        if !target.try_exists().map_err(|e| e.to_string())? {
            return Err("同名文件清单已变化，请重新查看并确认解压。".into());
        }
    }
    if claim_destination {
        ctl.check()?;
        output_guards.check(&dest)?;
        output_guards.allow_publication(dest.parent().ok_or("missing output parent")?)?;
        output_guards.check(&dest)?;
        if let Some(transaction) = transaction.as_ref() {
            validate_transaction_root(&transaction.root, stage.as_ref().unwrap().path())?;
        }
        // A directory pin can suppress NTFS propagation to its descendants.
        // Publishing the entire staged tree could expose stale inherited grants
        // even when the staging root happens to have only trusted principals.
        // Claim only the final root atomically after *all* contents are verified.
        // Each output is subsequently finalized within its actual parent.
        ctl.check()?;
        policy.validate_output()?;
        if dest.try_exists().map_err(|e|e.to_string())? {
            return Err("destination appeared during directory commit".into());
        }
        let leaf = dest.file_name().ok_or("missing destination leaf")?;
        #[cfg(windows)]
        {
            use std::os::windows::fs::OpenOptionsExt;
            let fallback_parent;
            let parent = if let Some(t) = transaction.as_ref() { &t.parent } else {
                let path = dest.parent().ok_or("missing output parent")?;
                fallback_parent = fs::OpenOptions::new().access_mode(0x200a0)
                    .share_mode(3).custom_flags(0x02200000).open(path).map_err(|e|e.to_string())?;
                validate_transaction_root(&fallback_parent,path)?;
                &fallback_parent
            };
            let created = crate::private_stage::create_journal_directory(parent, leaf)?;
            output_guards.exclusive_claim = true;
            #[cfg(target_pointer_width = "64")]
            { output_guards.direct_memory_claim = memory.is_some() && opts.selected.is_empty()
                && using_process_token() && crate::private_stage::direct_output_supported(&created); }
            let proof = created_directories::Identity::owned(&created)?;
            output_guards.record_created_output_dir(&dest, &created, proof)?;
            output_guards.selected_output_root = Some(dest.clone());
        }
        #[cfg(not(windows))]
        fs::create_dir(&dest).map_err(|e|e.to_string())?;
        output_guards.check(&dest)?;
        if transaction.is_some() && memory.is_none() && serial_publication && stage.as_ref().is_some_and(StagingDir::protected_stage) {
            file_publication_stage = true;
            publication_receipt = PhaseTimer::enabled().then_some([0usize;2]);
        }
        if PhaseTimer::enabled() { eprintln!("OA_PUBLICATION native_directory_claim=1"); }
    }
    drop(transaction.take());
    if memory.is_some() && stage.is_some() {
        // After an unsupported directory rename the fallback reads verified memory.
        // Release the staging handles and disk copy before creating more files.
        drop(stage_guards.take());
        drop(stage.take());
    }
    let staged = match &memory {
        Some(files) => StagedContents::Memory(files),
        None => StagedContents::Disk(stage.as_ref().unwrap().path()),
    };
    #[cfg(windows)]
    // The ledger records only directories whose FILE_CREATE succeeded. An
    // existing root may still acquire new empty children before cancellation.
    if !opts.selected.is_empty() {
        output_guards.selected_output_root = Some(dest.clone());
    }
    let conflict_policy=if journal.is_some() {"error"} else {opts.overwrite.as_str()};
    let file_count = entries.iter().filter(|e| !e.is_dir).count();
    let count = if matches!(conflict_policy, "error" | "skip" | "overwrite") && !file_publication_stage
        && (opts.selected.is_empty() || memory_selection)
        && file_count >= 128
        && entries
            .iter()
            .all(|e| e.is_dir || e.size <= 8 * 1024 * 1024)
    {
        publish_staged_files_parallel(
            &entries,
            &dest,
            staged,
            &ctl,
            &mut output_guards,
            opts.zone_identifier.as_ref(), journal.as_ref(), conflict_policy,
            opts.threads, opts.extraction_password_use.as_deref(), Some(opts),
        )?
    } else {
        let mut count = 0;
        let mut buffer = Vec::new();
        // Renamed files must leave the original names of the other outputs
        // available, including parent directories that have no explicit entry.
        let selected_outputs = if conflict_policy == "rename" && !opts.selected.is_empty() {
            Some(expected_tree(entries.iter().copied())?)
        } else {
            None
        };
        let output_names = selected_outputs.as_ref().unwrap_or(&expected);
        let reserved = |candidate: &Path| {
            candidate
                .strip_prefix(&dest)
                .is_ok_and(|relative| output_names.contains_key(&path_key(relative)))
        };
        for (i, e) in entries.iter().enumerate() {
            ctl.check()?;
            ctl.set(
                "extracting",
                Some((i * 100 / entries.len().max(1)) as u8),
                &e.name,
            );
            let rel = validate_name(&e.name)?;
            let target = dest.join(&rel);
            output_guards.check(&target)?;
            if e.is_dir {
                output_guards.create_dirs(&target)?;
                continue;
            }
            let Some(target) = track_target(target, &e.name, opts, |target| choose_target_reserving(
                target, conflict_policy, &mut |p| output_guards.check(p), reserved,
            ))?
            else {
                continue;
            };
            if skipped_before_decode.contains(e.name.as_str()) {
                return Err("同名文件清单已变化，请重新查看并确认解压。".into());
            }
            let parent = target.parent().ok_or("missing output directory")?;
            if !output_guards.pinned(parent) {
                output_guards.create_dirs(parent)?;
            }
            output_guards.check(parent)?;
            if file_publication_stage && try_publish_staged_file(
                staged, &rel, e, &target, conflict_policy == "overwrite" && replace_target(&target, opts)?, &ctl,
                stage_guards.as_mut().ok_or("missing private stage guards")?, &mut output_guards,journal.as_ref(),
            )? {
                // Content, ADS and exact times preceded the atomic commit;
                // the helper also finalized permissions before returning success.
                // The caller performs no additional file metadata writes.
                if let Some(receipt) = publication_receipt.as_mut() { receipt[0] += 1; }
                confirm_encrypted_output(e, opts.extraction_password_use.as_deref());
                count += 1;
                committed_files = count;
                continue;
            }
            output_guards.allow_publication(parent)?;
            with_output_temp(parent, &output_guards, |tmp| {
                staged.write_to(&rel, tmp.as_file_mut(), &mut buffer, e.size_known.then_some(e.size), || {
                    ctl.check()?;
                    Ok(true)
                })?;
                crate::motw::apply_to_file(tmp.as_file(), opts.zone_identifier.as_ref())?;
                restore_open_file_metadata(tmp.as_file(), e).map_err(|e| format!("file metadata: {e}"))?;
                ctl.check()?;
                output_guards.check_prepared(&target)?;
                drop(publish_output_recorded(tmp, &target, conflict_policy == "overwrite" && replace_target(&target, opts)?,journal.as_ref())?);
                Ok(())
            })?;
            if let Some(receipt) = publication_receipt.as_mut() { receipt[1] += 1; }
            confirm_encrypted_output(e, opts.extraction_password_use.as_deref());
            count += 1;
            committed_files = count;
        }
        count
    };
    committed_files = count;
    let directories = entries.iter().rev().filter(|e| e.is_dir);
    if directories.clone().next().is_some() {
        ctl.set("output-directory-metadata", None, "");
    }
    for e in directories {
        ctl.check()?;
        let path=dest.join(validate_name(&e.name)?);
        #[cfg(windows)]
        if output_guards.exclusive_claim {
            output_guards.restore_created_directory_metadata(&path, e)?;
            continue;
        }
        restore_metadata(&path,e).map_err(|e|format!("directory metadata: {e}"))?;
    }
    #[cfg(windows)]
    if let Some(capture)=&opts.verification_capture {capture.finish_reuse()?;}
    #[cfg(windows)]
    output_guards.created_output_dirs.clear();
    drop(stage_guards);
    if let Some([moved, copied]) = publication_receipt {
        eprintln!("OA_PUBLICATION same_volume_stage=1 moved={moved} copied={copied}");
    }
    Ok(count)
    })();
    if publication.is_err() && journal.is_none() && committed_files != 0 {
        ctl.report_partial(&dest, committed_files, false);
    }
    if let (Err(reason),Some(journal))=(&publication,&journal) {
        #[cfg(windows)]
        if !output_guards.exclusive_claim {return publication;}
        let errors=journal.rollback();
        drop(output_guards);
        if !errors.is_empty() || dest.try_exists().unwrap_or(true) {
            ctl.report_partial(&dest, 0, true);
            let examples=errors.iter().take(3).map(String::as_str).collect::<Vec<_>>().join("; ");
            return Err(format!("{reason}; partial destination retained (foreign, changed, or unremovable entries): {} {examples}",dest.display()));
        }
        return publication;
    }
    // Full split decoding can retain its ORIGINAL pins after successful output
    // commit. Capture suppresses issuance for a partial reuse operation: only
    // the continuously held original full proof can authorize future reuse.
    #[cfg(windows)]
    if publication.is_ok() && (split_streamed || zip_proof_eligible) && ctl.check().is_ok() {
        if let Some(capture)=&opts.verification_capture {
            capture.complete(source_path, source_guard, _volume_guards, all_entries);
        }
    }
    if publication.is_ok() {
        if stage.is_some() {
            ctl.set("cleaning-stage", None, "");
            drop(output_guards);
            drop(stage.take());
        }
        ctl.set("complete", Some(100), "Extraction complete");
    }
    publication
}

// Verify that the stage's owner and every allowed SID are trusted. A broad
// parent is supported only because the stage is created with a private DACL.
#[cfg(all(windows,test))]
fn private_stage_acl(path: &Path) -> Result<bool, String> {
    use std::os::windows::fs::OpenOptionsExt;
    let handle = match fs::OpenOptions::new()
        .access_mode(0x20080)
        .share_mode(3)
        .custom_flags(0x02200000)
        .open(path)
    {
        Ok(h) => h,
        Err(_) => return Ok(false),
    };
    if directory_attributes(&handle)? & 0x410 != 0x10 {
        return Ok(false);
    }
    private_stage_acl_handle(&handle)
}
#[cfg(windows)]
fn private_stage_acl_handle(handle: &File) -> Result<bool, String> {
    use std::{ffi::c_void, os::windows::io::AsRawHandle};
    #[link(name = "Advapi32")]
    extern "system" {
        fn GetSecurityInfo(
            handle: *mut c_void,
            kind: u32,
            info: u32,
            owner: *mut *mut c_void,
            group: *mut *mut c_void,
            dacl: *mut *mut c_void,
            sacl: *mut *mut c_void,
            descriptor: *mut *mut c_void,
        ) -> u32;
        fn ConvertSidToStringSidW(sid: *mut c_void, text: *mut *mut u16) -> i32;
        fn GetAce(acl: *mut c_void, index: u32, ace: *mut *mut c_void) -> i32;
        fn OpenProcessToken(process: *mut c_void, access: u32, token: *mut *mut c_void) -> i32;
        fn GetTokenInformation(
            token: *mut c_void,
            class: u32,
            buffer: *mut c_void,
            size: u32,
            needed: *mut u32,
        ) -> i32;
    }
    #[link(name = "Kernel32")]
    extern "system" {
        fn LocalFree(memory: *mut c_void) -> *mut c_void;
        fn CloseHandle(handle: *mut c_void) -> i32;
    }
    struct Allocation(*mut c_void);
    impl Drop for Allocation {
        fn drop(&mut self) {
            unsafe {
                LocalFree(self.0);
            }
        }
    }
    fn sid_text(sid: *mut c_void) -> Option<String> {
        let mut text = std::ptr::null_mut();
        if unsafe { ConvertSidToStringSidW(sid, &mut text) } == 0 {
            return None;
        }
        let _allocation = Allocation(text.cast());
        let mut len = 0;
        unsafe {
            while *text.add(len) != 0 {
                len += 1;
            }
            String::from_utf16(std::slice::from_raw_parts(text, len)).ok()
        }
    }
    let mut token = std::ptr::null_mut();
    if unsafe { OpenProcessToken(-1isize as *mut c_void, 8, &mut token) } == 0 {
        return Ok(false);
    }
    let mut needed = 0;
    unsafe {
        GetTokenInformation(token, 1, std::ptr::null_mut(), 0, &mut needed);
    }
    let mut buffer = vec![0u64; (needed as usize).div_ceil(8)];
    let queried =
        unsafe { GetTokenInformation(token, 1, buffer.as_mut_ptr().cast(), needed, &mut needed) };
    unsafe {
        CloseHandle(token);
    }
    if queried == 0 || buffer.is_empty() {
        return Ok(false);
    }
    let Some(current) = sid_text(unsafe { *(buffer.as_ptr().cast::<*mut c_void>()) }) else {
        return Ok(false);
    };
    let mut descriptor = std::ptr::null_mut();
    let mut dacl = std::ptr::null_mut();
    let mut owner = std::ptr::null_mut();
    let error = unsafe {
        GetSecurityInfo(
            handle.as_raw_handle(),
            1,
            5,
            &mut owner,
            std::ptr::null_mut(),
            &mut dacl,
            std::ptr::null_mut(),
            &mut descriptor,
        )
    };
    if error != 0 {
        return Ok(false);
    }
    let _allocation = Allocation(descriptor);
    if dacl.is_null() {
        return Ok(false);
    }
    let Some(owner) = sid_text(owner) else {
        return Ok(false);
    };
    if owner != current && !matches!(owner.as_str(), "S-1-5-18" | "S-1-5-32-544") {
        return Ok(false);
    }
    let count = unsafe { std::ptr::read_unaligned((dacl as *const u8).add(4).cast::<u16>()) };
    if count > 256 {
        return Ok(false);
    }
    for i in 0..count {
        let mut ace = std::ptr::null_mut();
        if unsafe { GetAce(dacl, i as u32, &mut ace) } == 0 {
            return Ok(false);
        }
        let raw = ace as *const u8;
        let kind = unsafe { *raw };
        let size = unsafe { std::ptr::read_unaligned(raw.add(2).cast::<u16>()) };
        if size < 12 || !matches!(kind, 0 | 1) {
            return Ok(false);
        } // ordinary allow/deny only
        if kind == 1 {
            continue;
        } // denies cannot expose data
        let Some(sid) = sid_text(unsafe { raw.add(8) } as *mut c_void) else {
            return Ok(false);
        };
        if sid != current
            && !(sid == "S-1-3-0" && unsafe { *raw.add(1) } & 8 != 0)
            && !matches!(sid.as_str(), "S-1-5-18" | "S-1-5-32-544" | "S-1-3-4")
        {
            return Ok(false);
        }
    }
    Ok(true)
}

enum StagingDir {
    Temporary(tempfile::TempDir),
    #[cfg(windows)]
    Private(crate::private_stage::PrivateStage),
}
impl StagingDir {
    fn protected_stage(&self) -> bool {
        #[cfg(windows)]
        { matches!(self, Self::Private(_)) }
        #[cfg(not(windows))]
        { false }
    }

    fn guards(&self, transaction_root: Option<&File>) -> Result<CheckedDirectories, String> {
        let mut guards = CheckedDirectories::owned_root(self.path());
        #[cfg(windows)]
        if let Some(root) = transaction_root.or_else(|| self.private_root()) {
            // Reopening without DELETE sharing conflicts with this dedicated
            // root handle, so register its clone before any descendant checks.
            guards.hold_directory(self.path().to_path_buf(), root.try_clone().map_err(|e| e.to_string())?, false);
            guards.private_stages.insert(self.path().to_path_buf());
        }
        #[cfg(not(windows))]
        let _ = transaction_root;
        Ok(guards)
    }
    #[cfg(windows)]
    fn private_root(&self) -> Option<&File> {
        match self { Self::Private(stage) => Some(stage.root()), _ => None }
    }
    fn path(&self) -> &Path {
        match self {
            Self::Temporary(temp) => temp.path(),
            #[cfg(windows)]
            Self::Private(temp) => temp.path(),
        }
    }
    #[cfg(test)]
    fn keep(self) -> PathBuf {
        match self {
            Self::Temporary(temp) => temp.keep(),
            #[cfg(windows)]
            Self::Private(temp) => temp.keep(),
        }
    }
}
/// Private output of one Explorer drag. Hold its directory identity until
/// preparation is abandoned or the shell accepts responsibility for the data.
#[cfg(windows)]
pub struct ShellDragDirectory {
    path: PathBuf,
    root: Option<File>,
    _parent_pin: File,
    _ancestors: CheckedDirectories,
    retained: AtomicBool,
}
#[cfg(windows)]
impl ShellDragDirectory {
    pub fn create() -> Result<Self, String> {
        Self::create_named("qing-zip-drag-")
    }
    fn create_named(prefix: &str) -> Result<Self, String> {
        Self::create_named_in(&std::env::temp_dir(), prefix)
    }
    fn create_named_in(parent: &Path, prefix: &str) -> Result<Self, String> {
        use std::os::windows::fs::OpenOptionsExt;
        let parent = absolute(parent.to_str().ok_or("invalid working directory")?)?;
        let mut ancestors = CheckedDirectories::default();
        ancestors.check(&parent)?;
        let pin = File::options()
            .access_mode(0x20081)
            .share_mode(3)
            .custom_flags(0x02200000)
            .open(&parent)
            .map_err(|e| e.to_string())?;
        validate_transaction_root(&pin, &parent)?;
        let (path, root, parent_pin) = crate::private_stage::create_drag_root(&parent, &pin, prefix)?;
        Ok(Self {
            path,
            root: Some(root),
            _parent_pin: parent_pin,
            _ancestors: ancestors,
            retained: AtomicBool::new(false),
        })
    }
    pub fn path(&self) -> &Path {
        &self.path
    }
    pub fn retain_for_shell(&self) {
        self.retained.store(true, Ordering::Release);
    }
    pub fn shell_read_finished(&self) {
        self.retained.store(false, Ordering::Release);
    }
    pub fn pin_for_read(&self) -> Result<File, String> {
        use std::os::windows::fs::OpenOptionsExt;
        let pin = File::options().access_mode(0x81).share_mode(1)
            .custom_flags(0x02200000).open(&self.path).map_err(|e| e.to_string())?;
        validate_transaction_root(&pin, &self.path)?;
        if directory_identity(&pin)? != directory_identity(self.root.as_ref().ok_or("missing drag root")?)? {
            return Err("drag export directory changed".into());
        }
        Ok(pin)
    }
}
#[cfg(windows)]
impl Drop for ShellDragDirectory {
    fn drop(&mut self) {
        use std::os::windows::fs::OpenOptionsExt;
        if self.retained.load(Ordering::Acquire) {
            return;
        }
        let Ok(strong) = self.pin_for_read() else { return };
        let Some(root) = self.root.take() else { return };
        let open = |access| {
            File::options()
                .access_mode(access)
                .share_mode(7)
                .custom_flags(0x02200000)
                .open(&self.path)
        };
        let Ok(anchor) = open(0x80) else { return };
        let Ok(id) = directory_identity(&root) else {
            return;
        };
        if directory_identity(&anchor).ok() != Some(id) {
            return;
        }
        // Walk only this operation's pinned, privately created directory.
        if let Ok(children) = fs::read_dir(&self.path) {
            for child in children.flatten() {
                let path = child.path();
                if path.is_dir() {
                    let _ = fs::remove_dir_all(path);
                } else {
                    if let Ok(file) = File::options()
                        .access_mode(0x180)
                        .share_mode(7)
                        .custom_flags(0x00200000)
                        .open(&path)
                    {
                        if let Ok(meta) = crate::private_stage::checked_metadata(&file) {
                            if meta.permissions().readonly() {
                                let mut permissions = meta.permissions();
                                permissions.set_readonly(false);
                                let _ = file.set_permissions(permissions);
                            }
                        }
                    }
                    let _ = fs::remove_file(path);
                }
            }
        }
        drop(strong);
        drop(root);
        // The anchor keeps the ID alive across reopening with DELETE access.
        // The kernel only removes an empty directory; no replacement is walked.
        let Ok(delete) = open(0x10080) else { return };
        if directory_identity(&delete).ok() == Some(id) {
            crate::private_stage::delete_empty_directory(&delete);
        }
    }
}

// Both system TEMP and the output volume can have shared parents. The same
// protected directory and identity checks apply before exposing the pathname.
#[cfg(windows)]
fn try_private_stage(
    parent: &Path,
    guards: &mut CheckedDirectories,
) -> Result<Result<StagingDir, String>, String> {
    use std::os::windows::fs::OpenOptionsExt;
    guards.check(parent)?;
    let parent_handle = match fs::OpenOptions::new().access_mode(0x20081).share_mode(3)
        .custom_flags(0x02200000).open(parent)
    {
        Ok(handle) => handle,
        Err(error) => return Ok(Err(error.to_string())),
    };
    validate_transaction_root(&parent_handle, parent)?;
    let stage = match crate::private_stage::create(parent, &parent_handle) {
        Ok(stage) => stage,
        Err(error) => return Ok(Err(error)),
    };
    validate_transaction_root(stage.root(), stage.path())?;
    if !private_stage_acl_handle(stage.root())? {
        return Err("temporary stage is not private".into());
    }
    Ok(Ok(StagingDir::Private(stage)))
}

fn new_fallback_stage(parent: &Path, guards: &mut CheckedDirectories) -> Result<StagingDir, String> {
    #[cfg(windows)]
    {
        let parent = absolute(parent.to_str().ok_or("invalid temporary directory")?)?;
        try_private_stage(&parent, guards)?
    }
    #[cfg(not(windows))]
    {
        guards.check(parent)?;
        tempfile::Builder::new().prefix(".qing-zip-stage-").tempdir_in(parent)
            .map(StagingDir::Temporary).map_err(|e| e.to_string())
    }
}

fn has_rar_signature(source: &mut File) -> bool {
    let mut header = [0; 8];
    if source.rewind().is_err() { return false; }
    let read = source.read_exact(&mut header);
    let _ = source.rewind();
    read.is_ok() && (header == *b"Rar!\x1a\x07\x01\x00" || header[..7] == *b"Rar!\x1a\x07\x00")
}

fn new_rar_destination_stage(
    dest: &Path,
    entries: &[Entry],
    guards: &mut CheckedDirectories,
) -> Result<Option<StagingDir>, String> {
    #[cfg(all(windows, target_pointer_width = "64"))]
    {
        let Some(parent) = dest.parent().unwrap_or(dest).ancestors().find(|path| path.is_dir()) else {
            return Ok(None);
        };
        // RAR uses the existing verified per-file publication path, which can
        // temporarily need space for both the stage and the final copy.
        if file_stage_reservation(entries).is_none_or(|required| !has_stage_space(parent, required)) {
            return Ok(None);
        }
        guards.check(parent)?;
        if !parent.ancestors().all(|path| guards.pinned(path)) {
            return Ok(None);
        }
        Ok(try_private_stage(parent, guards)?.ok())
    }
    #[cfg(not(all(windows, target_pointer_width = "64")))]
    {
        let _ = (dest, entries, guards);
        Ok(None)
    }
}
fn create_staged_output(target: &Path, guards: &mut CheckedDirectories) -> Result<File, String> {
    let parent = target.parent().ok_or("missing staged parent")?;
    if !guards.pinned(parent) {
        guards.create_dirs(parent)?;
    }
    // This still checks every weak ancestor as well as the new leaf.
    guards.check(target)?;
    fs::OpenOptions::new().write(true).create_new(true).open(target).map_err(|e| e.to_string())
}

struct MemoryOutput<'a> {
    entry: &'a Entry,
    target: PathBuf,
    bytes: &'a MemoryChunk,
}

fn open_prepared_stage_output(target: &Path, guards: &CheckedDirectories) -> Result<File, String> {
    let checked_create = || {
        guards.check_prepared(target)?;
        File::options().write(true).create_new(true).open(target)
            .map_err(|error| error.to_string())
    };
    #[cfg(windows)]
    let output = match target.parent().and_then(|p| guards.private_metadata_parent(p)) {
        Some(parent) => {
            let leaf = target.file_name().ok_or("missing stage filename")?;
            crate::private_stage::create_child_file(parent, leaf)?
        }
        None => checked_create()?,
    };
    #[cfg(not(windows))]
    let output = checked_create()?;
    Ok(output)
}

fn write_verified_bytes(
    entry: &Entry, target: &Path, bytes: &[u8],
    guards: &CheckedDirectories,
    ctl: &JobControl,
) -> Result<(), String> {
    use std::io::Write;
    ctl.check()?;
    if !entry.size_known || bytes.len() as u64 != entry.size {
        return Err("verified memory file length does not match archive".into());
    }
    let mut output = open_prepared_stage_output(target, guards)?;
    for chunk in bytes.chunks(64 * 1024) {
        ctl.check()?;
        output.write_all(chunk).map_err(|error| error.to_string())?;
    }
    restore_open_file_metadata(&output, entry)
}

fn stage_verified_memory(
    files: &MemoryFiles,
    entries: &[Entry],
    root: &Path,
    guards: &mut CheckedDirectories,
    ctl: &JobControl,
    thread_limit: Option<u32>,
) -> Result<(), String> {
    use std::sync::atomic::AtomicUsize;
    let _timer = PhaseTimer::new("stage-verified-memory");
    ctl.check()?;
    if files.len() != entries.iter().filter(|entry| !entry.is_dir).count() {
        return Err("verified memory file count does not match archive".into());
    }
    let mut jobs = Vec::with_capacity(files.len());
    let mut directories = HashSet::new();
    for entry in entries {
        ctl.check()?;
        let relative = validate_name(&entry.name)?;
        let target = root.join(&relative);
        let directory = if entry.is_dir {
            target.as_path()
        } else {
            target.parent().ok_or("missing staged parent")?
        };
        if !directories.contains(directory) {
            guards.create_dirs(directory)?;
            directories.insert(directory.to_path_buf());
        }
        if !entry.is_dir {
            let bytes = files.get(&path_key(&relative)).ok_or("verified memory entry missing")?;
            jobs.push(MemoryOutput { entry, target, bytes });
        }
    }
    // All directories are prepared before sharing their guards. Only strong
    // direct parents inside this private stage qualify for handle-relative create.
    let guards: &CheckedDirectories = guards;
    let next = AtomicUsize::new(0);
    let completed = AtomicUsize::new(0);
    let bytes_done = std::sync::atomic::AtomicU64::new(0);
    let bytes_total = jobs.iter().try_fold(0u64, |sum, job| {
        job.entry.size_known.then(|| sum.checked_add(job.entry.size)).flatten()
    });
    ctl.report_files("staging-files", "", 0, jobs.len(), bytes_total.map(|_| 0), bytes_total);
    let stopped = AtomicBool::new(false);
    let consume = || -> Result<(), String> {
        while !stopped.load(Ordering::Acquire) {
            let Some(job) = jobs.get(next.fetch_add(1, Ordering::Relaxed)) else { break };
            if let Err(error) = ctl.check().and_then(|()| job.bytes.decoded()).and_then(|bytes| {
                write_verified_bytes(job.entry, &job.target, &bytes, guards, ctl)
            }) {
                stopped.store(true, Ordering::Release);
                return Err(error);
            }
            if bytes_total.is_some() {
                bytes_done.fetch_add(job.entry.size, Ordering::Relaxed);
            }
            let done = completed.fetch_add(1, Ordering::Relaxed) + 1;
            if done == 1 || done == jobs.len() || done % 64 == 0 {
                ctl.report_files("staging-files", &job.entry.name, done, jobs.len(),
                    bytes_total.map(|_| bytes_done.load(Ordering::Relaxed)), bytes_total);
            }
        }
        Ok(())
    };
    let workers = thread::available_parallelism().map_or(1, |n| n.get())
        .min(thread_limit.unwrap_or(4).clamp(1, 4) as usize);
    if workers == 1 || jobs.len() < 128 {
        consume()?;
    } else {
        thread::scope(|scope| {
            let mut handles = Vec::with_capacity(workers);
            let mut result = Ok(());
            for _ in 0..workers {
                match thread::Builder::new().spawn_scoped(scope, &consume) {
                    Ok(handle) => handles.push(handle),
                    Err(error) => {
                        stopped.store(true, Ordering::Release);
                        result = Err(error.to_string());
                        break;
                    }
                }
            }
            for handle in handles {
                let outcome = handle.join().unwrap_or_else(|_| Err("private stage writer panicked".into()));
                result = result.and(outcome);
            }
            result
        })?;
    }
    ctl.check()
}

// Reserve enough space for both the complete stage and the existing copy
// fallback. A nearly-full target must retain the other-volume TEMP route.
fn file_stage_reservation(entries: &[Entry]) -> Option<u64> {
    let mut total = 0u64;
    for entry in entries {
        if !entry.size_known { return None; }
        total = total.checked_add(entry.size)?;
    }
    total.checked_mul(2)?.checked_add(64 * 1024 * 1024)?
        .checked_add((entries.len() as u64).checked_mul(4096)?)
}
#[cfg(all(windows, target_pointer_width = "64"))]
fn has_stage_space(parent: &Path, required: u64) -> bool {
    available_stage_space(parent).is_some_and(|available| available >= required)
}

#[cfg(windows)]
fn available_stage_space(parent: &Path) -> Option<u64> {
    use std::os::windows::ffi::OsStrExt;
    #[link(name = "Kernel32")]
    extern "system" {
        fn GetDiskFreeSpaceExW(path: *const u16, available: *mut u64, total: *mut u64, free: *mut u64) -> i32;
    }
    let wide: Vec<_> = parent.as_os_str().encode_wide().chain(Some(0)).collect();
    let mut available = 0;
    unsafe {
        (GetDiskFreeSpaceExW(wide.as_ptr(), &mut available, std::ptr::null_mut(), std::ptr::null_mut()) != 0)
            .then_some(available)
    }
}
#[cfg(all(windows, target_pointer_width = "64"))]
fn using_process_token() -> bool {
    use std::{ffi::c_void, os::windows::io::{FromRawHandle, OwnedHandle}};
    #[link(name = "Advapi32")]
    extern "system" {
        fn OpenThreadToken(thread: *mut c_void, access: u32, as_self: i32, token: *mut *mut c_void) -> i32;
    }
    let mut token = std::ptr::null_mut();
    if unsafe { OpenThreadToken(-2isize as *mut c_void, 8, 1, &mut token) } != 0 {
        drop(unsafe { OwnedHandle::from_raw_handle(token) });
        return false;
    }
    std::io::Error::last_os_error().raw_os_error() == Some(1008) // ERROR_NO_TOKEN
}

fn new_file_publication_stage(
    archive: &str, dest: &Path, safe_projection: bool, entries: &[Entry],
    guards: &mut CheckedDirectories,
) -> Result<Option<StagingDir>, String> {
    #[cfg(all(windows, target_pointer_width = "64"))]
    {
        use std::os::windows::fs::OpenOptionsExt;
        if !safe_projection || !dest.is_dir() { return Ok(None); }
        let Some(required) = file_stage_reservation(entries) else { return Ok(None); };
        let Some(parent) = dest.parent().filter(|p| p.is_dir()) else { return Ok(None); };
        if attribute_query_path(parent).is_none() { return Ok(None); }
        let mut magic = [0; 6];
        let mut input = File::open(archive).map_err(|e| e.to_string())?;
        if input.read_exact(&mut magic).is_err()
            || !(magic == *b"7z\xbc\xaf'\x1c" || magic[..4] == *b"PK\x03\x04" || magic[..4] == *b"PK\x05\x06") {
            return Ok(None);
        }
        guards.check(parent)?;
        if !parent.ancestors().all(|p| guards.pinned(p)) { return Ok(None); }
        let handle = match fs::OpenOptions::new().access_mode(0x200a0).share_mode(3)
            .custom_flags(0x02200000).open(parent) {
            Ok(handle) => handle, Err(_) => return Ok(None),
        };
        validate_transaction_root(&handle, parent)?;
        if !crate::private_stage::supports_file_publication(&handle)? { return Ok(None); }
        if !has_stage_space(parent, required) { return Ok(None); }
        let stage = match crate::private_stage::create(parent, &handle) {
            Ok(stage) => stage, Err(_) => return Ok(None),
        };
        validate_transaction_root(stage.root(), stage.path())?;
        if !private_stage_acl_handle(stage.root())? { return Err("file publication stage is not private".into()); }
        Ok(Some(StagingDir::Private(stage)))
    }
    #[cfg(not(all(windows, target_pointer_width = "64")))]
    { let _ = (archive, dest, safe_projection, entries, guards); Ok(None) }
}

fn try_publish_staged_file(
    staged: StagedContents<'_>, relative: &Path, entry: &Entry, target: &Path,
    replace: bool, ctl: &JobControl, stage_guards: &mut CheckedDirectories,
    output_guards: &mut CheckedDirectories, journal:Option<&PublicationJournal>,
) -> Result<bool, String> {
    #[cfg(all(windows, target_pointer_width = "64"))]
    {
        use std::os::windows::fs::OpenOptionsExt;
        let StagedContents::Disk(root) = staged else { return Ok(false); };
        let Some(modified) = archive_modified_time(&entry.modified) else { return Ok(false); };
        let source = root.join(relative);
        stage_guards.check(&source)?;
        let source_parent = source.parent().ok_or("missing staged parent")?;
        let Some(source_pin) = stage_guards.private_metadata_parent(source_parent) else { return Ok(false); };
        let parent = target.parent().ok_or("missing publication parent")?;
        output_guards.allow_publication(parent)?;
        output_guards.check(target)?;
        let Some((existing, _)) = output_guards.held.get(parent) else { return Ok(false); };
        let parent_pin = match fs::OpenOptions::new().access_mode(0x200a0).share_mode(3)
            .custom_flags(0x02200000).open(parent) {
            Ok(pin) => pin, Err(_) => return Ok(false),
        };
        if directory_identity(existing)? != directory_identity(&parent_pin)?
            || directory_attributes(&parent_pin)? & 0x410 != 0x10 {
            return Err("publication parent identity changed".into());
        }
        match crate::private_stage::publish_verified_file_journaled(
            source_pin, source.file_name().ok_or("missing source leaf")?, &parent_pin,
            target.file_name().ok_or("missing destination leaf")?, entry.size, modified,
            entry.attributes.contains('R'), replace, journal,
            || { ctl.check()?; output_guards.check(target) },
        )? {
            crate::private_stage::FilePublication::Unavailable => Ok(false),
            crate::private_stage::FilePublication::Committed(file) => { drop(file); Ok(true) },
        }
    }
    #[cfg(not(all(windows, target_pointer_width = "64")))]
    { let _ = (staged, relative, entry, target, replace, ctl, stage_guards, output_guards); Ok(false) }
}
struct DirectoryTransaction {
    // Release the no-delete-sharing root pin before a still-owned TempDir is
    // removed, including when an archive fails qualification.
    root: File,
    parent: File,
    stage: Option<StagingDir>,
}
#[cfg(all(test, windows))]
pub(crate) fn pin_committed_tree(
    root: &Path,
    expected: &BTreeMap<String, (bool, u64)>,
) -> Result<Vec<crate::private_stage::PermissionNode>, String> {
    use std::os::windows::{
        fs::OpenOptionsExt,
        io::AsRawHandle,
    };
    #[link(name = "Kernel32")]
    extern "system" {
        fn GetFileInformationByHandle(handle: *mut std::ffi::c_void, info: *mut u32) -> i32;
    }
    let mut pins = Vec::with_capacity(expected.len());
    let mut pending = vec![(root.to_path_buf(), None)];
    let mut found = HashSet::new();
    while let Some((directory, parent_index)) = pending.pop() {
        for item in fs::read_dir(directory).map_err(|e| e.to_string())? {
            let path = item.map_err(|e| e.to_string())?.path();
            let key = path_key(path.strip_prefix(root).map_err(|e| e.to_string())?);
            let &(is_dir, size) = expected.get(&key).ok_or("unexpected committed entry")?;
            let pin = fs::OpenOptions::new()
                // READ_DATA/LIST_DIRECTORY is necessary for Windows to enforce
                // this pin's write/delete sharing restrictions. Attributes and
                // security-only access does not reliably activate share checks.
                .access_mode(0x60081)
                .share_mode(1)
                .custom_flags(0x02200000)
                .open(&path)
                .map_err(|e| e.to_string())?;
            // One fresh handle query covers type, length, reparse attributes and
            // link count. Do not query Metadata and then repeat the same I/O for
            // hard-link validation on every published file.
            let mut info = [0u32; 13];
            if unsafe { GetFileInformationByHandle(pin.as_raw_handle(), info.as_mut_ptr()) } == 0 {
                return Err(std::io::Error::last_os_error().to_string());
            }
            let attributes = info[0];
            let actual_size = (u64::from(info[8]) << 32) | u64::from(info[9]);
            if !found.insert(key)
                || attributes & 0x400 != 0
                || (attributes & 0x10 != 0) != is_dir
                || (!is_dir && (attributes & 0x40 != 0 || actual_size != size))
            {
                return Err("committed entry identity or type changed".into());
            }
            if is_dir {
                pending.push((path, Some(pins.len())));
            } else {
                if info[10] != 1 {
                    return Err("hard linked committed entry rejected".into());
                }
            }
            pins.push(crate::private_stage::PermissionNode {
                file: pin,
                parent_index,
                is_dir,
            });
        }
    }
    if found.len() != expected.len() {
        return Err("committed entries missing".into());
    }
    Ok(pins)
}
// Stage privately on the destination volume when its storage and permissions qualify.
fn new_directory_stage(
    path: &str,
    dest: &Path,
    safe_projection: bool,
    guards: &mut CheckedDirectories,
    entries: &[Entry],
    reserve: bool,
) -> Result<Option<DirectoryTransaction>, String> {
    #[cfg(all(windows, target_pointer_width = "64"))]
    {
        use std::os::windows::fs::OpenOptionsExt;
        if !safe_projection || dest.try_exists().map_err(|e| e.to_string())? {
            return Ok(None);
        }
        let Some(parent) = dest.parent() else {
            return Ok(None);
        };
        if !parent.is_dir() {
            return Ok(None);
        }
        // Header signatures also cover the first standard split volume; unknown
        // formats retain the existing decoder/stage semantics.
        let mut magic = [0; 6];
        let mut input = File::open(path).map_err(|e| e.to_string())?;
        if input.read_exact(&mut magic).is_err()
            || !(magic == *b"7z\xbc\xaf'\x1c"
                || magic[..4] == *b"PK\x03\x04"
                || magic[..4] == *b"PK\x05\x06")
        {
            return Ok(None);
        }
        guards.check(parent)?;
        if !parent.ancestors().all(|part| guards.pinned(part)) {
            return Ok(None);
        }
        let parent_handle = match fs::OpenOptions::new()
            .access_mode(0x200a0)
            .share_mode(3)
            .custom_flags(0x02200000)
            .open(parent)
        {
            Ok(handle) => handle,
            Err(_) => return Ok(None),
        };
        validate_transaction_root(&parent_handle, parent)?;
        if reserve {
            // Copy publication inherits storage attributes and uses the effective
            // token. Whole-tree ACL derivation uses the process token.
            let Some(required) = file_stage_reservation(entries) else { return Ok(None); };
            if !using_process_token() || !has_stage_space(parent, required)
                || !crate::private_stage::supports_file_publication(&parent_handle)? {
                return Ok(None);
            }
        }
        let private_parent = private_stage_acl_handle(&parent_handle)?;
        if (!private_parent || reserve) && !crate::private_stage::supports_inheritance(&parent_handle)? {
            if private_parent || !using_process_token() { return Ok(None); }
            let Some(required) = file_stage_reservation(entries) else { return Ok(None); };
            if !has_stage_space(parent, required) { return Ok(None); }
            // A missing capability (including witness creation/access) always
            // preserves the ordinary per-file publication route.
            if !crate::private_stage::qualifies_legacy_parent(parent, &parent_handle)? { return Ok(None); }
        }
        // An inherited-private TempDir can hold the verified data, but only an
        // explicitly protected stage is eligible for same-volume file moves.
        // Prefer that stage even in an already-private destination parent.
        if let Ok(temp) = crate::private_stage::create(parent, &parent_handle) {
            let root = temp.root().try_clone().map_err(|e| e.to_string())?;
            validate_transaction_root(&root, temp.path())?;
            if !private_stage_acl_handle(&root)?
                || (reserve && !crate::private_stage::supports_file_publication(&root)?) {
                return Ok(None);
            }
            return Ok(Some(DirectoryTransaction {
                stage: Some(StagingDir::Private(temp)),
                root,
                parent: parent_handle,
            }));
        }
        if private_parent {
            let temp = match tempfile::Builder::new()
                .prefix(".open-archive-stage-")
                .tempdir_in(parent)
            {
                Ok(temp) => temp,
                Err(_) => return Ok(None),
            };
            let root = match fs::OpenOptions::new()
                .access_mode(0x30080)
                .share_mode(1)
                .custom_flags(0x02200000)
                .open(temp.path())
            {
                Ok(root) => root,
                Err(_) => return Ok(None),
            };
            validate_transaction_root(&root, temp.path())?;
            if !private_stage_acl_handle(&root)?
                || (reserve && !crate::private_stage::supports_file_publication(&root)?) {
                return Ok(None);
            }
            return Ok(Some(DirectoryTransaction {
                stage: Some(StagingDir::Temporary(temp)),
                root,
                parent: parent_handle,
            }));
        }
        Ok(None)
    }
    #[cfg(not(all(windows, target_pointer_width = "64")))]
    {
        let _ = (path, dest, safe_projection, guards, entries, reserve);
        Ok(None)
    }
}
fn validate_transaction_root(root: &File, path: &Path) -> Result<(), String> {
    #[cfg(windows)]
    {
        use std::os::windows::fs::OpenOptionsExt;
        if directory_attributes(root)? & 0x410 != 0x10 {
            return Err("changed transaction root".into());
        }
        let current = fs::OpenOptions::new()
            .access_mode(0x80)
            .share_mode(7)
            .custom_flags(0x02200000)
            .open(path)
            .map_err(|e| e.to_string())?;
        if directory_identity(root)? != directory_identity(&current)?
            || directory_attributes(&current)? & 0x410 != 0x10
        {
            return Err("transaction root identity changed".into());
        }
    }
    #[cfg(not(windows))]
    let _ = (root, path);
    Ok(())
}
fn normalize_staged_entry(
    path: &Path,
    entry: &Entry,
    meta: &fs::Metadata,
    ctl: &JobControl,
    guards: &mut CheckedDirectories,
    metadata_changed: bool,
) -> Result<(), String> {
    ctl.check()?;
    #[cfg(not(windows))]
    let _ = metadata_changed;
    #[cfg(windows)]
    {
        use std::os::windows::fs::MetadataExt;
        let attributes = if entry.is_dir { 0x10 } else { 0x20 }
            | if entry.attributes.contains('R') { 1 } else { 0 };
        let modified = archive_modified_time(&entry.modified);
        // ADS writes can change mtime after this snapshot was read. Never
        // skip restoration based on pre-marking metadata.
        if !metadata_changed
            && meta.file_attributes() == attributes
            && modified.is_none_or(|time| meta.modified().ok() == Some(time))
        {
            return Ok(());
        }
    }
    if entry.is_dir {
        guards.allow_publication(&path)?;
    }
    guards.check(&path)?;
    #[cfg(windows)]
    {
        let attrs = if entry.is_dir { 0x10 } else { 0x20 }
            | if entry.attributes.contains('R') { 1 } else { 0 };
        set_path_attributes(path, attrs)?;
    }
    restore_metadata(&path, entry).map_err(|e| format!("staged metadata: {e}"))?;
    Ok(())
}
/// SetFileAttributesW on a plain path fails beyond MAX_PATH. Open through std,
/// which adds the long-path prefix itself, and set the attributes on the handle.
/// The leaf itself is opened, never a reparse target.
#[cfg(windows)]
fn set_path_attributes(path: &Path, attributes: u32) -> Result<(), String> {
    use std::os::windows::{fs::OpenOptionsExt, io::AsRawHandle};
    #[repr(C)]
    struct FileBasicInfo { creation: i64, access: i64, write: i64, change: i64, attributes: u32 }
    #[link(name = "Kernel32")]
    extern "system" {
        fn SetFileInformationByHandle(handle: *mut std::ffi::c_void, class: i32,
            info: *const std::ffi::c_void, size: u32) -> i32;
    }
    let file = fs::OpenOptions::new().access_mode(0x100).share_mode(7)
        .custom_flags(0x02200000).open(path).map_err(|e| e.to_string())?;
    // Zero times leave them unchanged.
    let info = FileBasicInfo { creation: 0, access: 0, write: 0, change: 0, attributes };
    if unsafe { SetFileInformationByHandle(file.as_raw_handle(), 0,
        (&info as *const FileBasicInfo).cast(), std::mem::size_of::<FileBasicInfo>() as u32) } == 0 {
        return Err(std::io::Error::last_os_error().to_string());
    }
    Ok(())
}
#[cfg(test)]
fn rename_directory_noclobber(root: &File, target: &Path) -> Result<bool, String> {
    rename_handle_noclobber_in(root, target, None)
}
#[cfg(any(windows, test))]
fn rename_handle_noclobber_in(
    root: &File,
    target: &Path,
    parent: Option<&File>,
) -> Result<bool, String> {
    #[cfg(all(windows, target_pointer_width = "64"))]
    {
        use std::os::windows::{ffi::OsStrExt, io::AsRawHandle};
        #[link(name = "Ntdll")]
        extern "system" {
            fn NtSetInformationFile(
                handle: *mut std::ffi::c_void,
                status: *mut usize,
                info: *const std::ffi::c_void,
                size: u32,
                class: u32,
            ) -> i32;
        }
        #[link(name = "Kernel32")]
        extern "system" {
            fn SetFileInformationByHandle(
                handle: *mut std::ffi::c_void,
                class: i32,
                info: *const std::ffi::c_void,
                size: u32,
            ) -> i32;
        }
        let name = if parent.is_some() {
            target
                .file_name()
                .ok_or("missing destination name")?
                .encode_wide()
                .collect::<Vec<_>>()
        } else {
            target.as_os_str().encode_wide().collect::<Vec<_>>()
        };
        if !target.is_absolute() || name.len() > 32767 || name.contains(&0) {
            return Ok(false);
        }
        let size = 22 + name.len() * 2;
        let mut buffer = vec![0u64; size.div_ceil(8)];
        let raw = buffer.as_mut_ptr().cast::<u8>();
        unsafe {
            if let Some(parent) = parent {
                std::ptr::write_unaligned(
                    raw.add(8).cast::<*mut std::ffi::c_void>(),
                    parent.as_raw_handle(),
                );
            }
            std::ptr::write_unaligned(raw.add(16).cast::<u32>(), (name.len() * 2) as u32);
            std::ptr::copy_nonoverlapping(name.as_ptr().cast::<u8>(), raw.add(20), name.len() * 2);
            let success = if parent.is_some() {
                let mut status = [0usize; 2];
                NtSetInformationFile(
                    root.as_raw_handle(),
                    status.as_mut_ptr(),
                    raw.cast(),
                    size as u32,
                    10,
                ) >= 0
            } else {
                SetFileInformationByHandle(root.as_raw_handle(), 3, raw.cast(), size as u32) != 0
            };
            if success {
                return Ok(true);
            }
        }
        // A competitor's directory is never replaced. Old publication handles
        // existing-destination collision policies after an unsupported commit.
        Ok(false)
    }
    #[cfg(not(all(windows, target_pointer_width = "64")))]
    {
        let _ = (root, target, parent);
        Ok(false)
    }
}

struct OutputTemp {
    #[cfg(windows)]
    inner: crate::private_stage::PrivateOutputFile,
    #[cfg(not(windows))]
    inner: Option<tempfile::NamedTempFile>,
}
impl OutputTemp {
    fn as_file(&self) -> &File {
        #[cfg(windows)] { self.inner.as_file() }
        #[cfg(not(windows))] { self.inner.as_ref().expect("owned output").as_file() }
    }
    fn as_file_mut(&mut self) -> &mut File {
        #[cfg(windows)] { self.inner.as_file_mut() }
        #[cfg(not(windows))] { self.inner.as_mut().expect("owned output").as_file_mut() }
    }
    #[cfg(test)]
    fn path(&self) -> &Path {
        #[cfg(windows)] { self.inner.path() }
        #[cfg(not(windows))] { self.inner.as_ref().expect("owned output").path() }
    }
    fn abort(&mut self) -> Result<(), String> {
        #[cfg(windows)] { self.inner.abort() }
        #[cfg(not(windows))] {
            self.inner.take().map_or(Ok(()), |file| file.close().map_err(|e| e.to_string()))
        }
    }
}
impl std::io::Write for OutputTemp {
    fn write(&mut self, bytes: &[u8]) -> std::io::Result<usize> { self.as_file_mut().write(bytes) }
    fn flush(&mut self) -> std::io::Result<()> { self.as_file_mut().flush() }
}
/// Copy the archive bytes and Windows zone marker into a newly claimed name.
/// The same private output transaction used by extraction pins the destination;
/// an existing file cannot be overwritten or substituted at publication.
#[cfg(windows)]
pub fn copy_archive_file(source: &Path, destination: &Path) -> Result<(), String> {
    copy_pinned_file(source, destination, |_| Ok(()))
}

/// Save As must produce an independently usable archive. Plain file exports
/// (including an externally edited document) use copy_archive_file instead.
#[cfg(windows)]
pub fn save_archive_as(source: &Path, destination: &Path, password: Option<String>) -> Result<(), String> {
    let volume_error = "分卷或无法确认完整的压缩包不能单独另存。请复制整套分卷，或解压后重新压缩。";
    copy_pinned_file(source, destination, |file| {
        let name = source.file_name().and_then(|value| value.to_str()).unwrap_or_default().to_ascii_lowercase();
        let extension = source.extension().and_then(|value| value.to_str()).unwrap_or_default().to_ascii_lowercase();
        if (extension.len() >= 3 && extension.bytes().all(|b| b.is_ascii_digit()))
            || !matches!(crate::deep_volume_plan::classify(&name, &[]), crate::deep_volume_plan::Member::Ordinary)
            || (extension.len() == 3 && matches!(extension.as_bytes()[0], b'r'..=b'z')
                && extension.as_bytes()[1..].iter().all(u8::is_ascii_digit))
        {
            return Err(volume_error.into());
        }
        let mut prefix = [0; 8];
        let size = file.metadata().map_err(|e| e.to_string())?.len().min(8) as usize;
        let signature = &mut prefix[..size];
        file.read_exact(signature).map_err(|e| e.to_string())?;
        if matches!(extension.as_str(), "zip" | "zipx")
            || signature.starts_with(b"PK\x03\x04") || signature.starts_with(b"PK\x05\x06") || signature.starts_with(b"PK\x07\x08")
        {
            if zip_volume_view::single_disk_record(file)?.is_none() {
                return Err(volume_error.into());
            }
        } else if extension == "rar" || signature.starts_with(b"Rar!\x1a\x07") {
            let options = EngineOptions { password, ..Default::default() };
            let properties = archive_properties::read(&source.to_string_lossy(), &options)
                .map_err(|e| format!("{volume_error}（{e}）"))?;
            let single = !properties.partial && properties.layers.iter().any(|layer| {
                let fields = &layer.fields;
                fields.get("Type").is_some_and(|v| matches!(v.to_ascii_lowercase().as_str(), "rar" | "rar5"))
                    && fields.get("Multivolume").is_some_and(|v| v == "-")
                    && fields.get("Volumes").is_some_and(|v| v == "1")
            });
            if !single { return Err(volume_error.into()); }
        }
        file.rewind().map_err(|e| e.to_string())
    })
}

#[cfg(windows)]
fn copy_pinned_file(source: &Path, destination: &Path, validate: impl FnOnce(&mut File) -> Result<(), String>) -> Result<(), String> {
    let mut input = crate::engine_stream::pin(source)?;
    validate(&mut input)?;
    let before = crate::private_stage::checked_metadata(&input)?;
    let zone = crate::motw::archive_context(source)?;
    let parent = destination.parent().ok_or("missing output directory")?;
    let mut guards = CheckedDirectories::default();
    guards.check(destination)?;
    guards.allow_publication(parent)?;
    with_output_temp(parent, &guards, |output| {
        crate::motw::apply_to_file(output.as_file(), Some(&zone))?;
        let count = std::io::copy(&mut *input, output.as_file_mut()).map_err(|e| e.to_string())?;
        let after = crate::private_stage::checked_metadata(&input)?;
        if count != before.len() || after.len() != count || after.modified().ok() != before.modified().ok() {
            return Err("archive changed during copy".into());
        }
        output.as_file().sync_all().map_err(|e| e.to_string())?;
        publish_output(output, destination, false).map(drop)
    })
}

#[cfg(windows)]
pub(crate) fn publish_adapter_file(
    source: &Path, destination: &Path, opts: &EngineOptions,
    zone: Option<&crate::motw::ZoneIdentifier>, check: impl FnOnce() -> Result<(), String>,
) -> Result<(), String> {
    let mut input = File::open(source).map_err(|e| e.to_string())?;
    let parent = destination.parent().ok_or("missing output directory")?;
    let mut guards = CheckedDirectories::default();
    guards.check(destination)?;
    guards.create_dirs(parent)?;
    guards.allow_publication(parent)?;
    with_output_temp(parent, &guards, |output| {
        std::io::copy(&mut input, output).map_err(|e| e.to_string())?;
        if let Ok(modified) = input.metadata().and_then(|m| m.modified()) {
            output.as_file().set_times(std::fs::FileTimes::new().set_modified(modified))
                .map_err(|e| e.to_string())?;
        }
        check()?;
        guards.check_prepared(destination)?;
        crate::motw::apply_to_file(output.as_file(), zone)?;
        publish_output(output, destination, replace_target(destination, opts)?).map(drop)
    })
}

fn output_temp(parent: &Path, guards: &CheckedDirectories) -> Result<OutputTemp, String> {
    output_temp_named(parent,guards,None)
}
fn output_temp_named(parent: &Path, guards: &CheckedDirectories, direct: Option<&Path>) -> Result<OutputTemp,String> {
    #[cfg(feature = "output-phase-profile")]
    let _phase = crate::output_profile::Span::new("output_temp");
    #[cfg(windows)] {
        use std::os::windows::fs::OpenOptionsExt;
        guards.check_prepared(parent)?;
        let (held, _) = guards.held.get(parent).ok_or("missing output parent guard")?;
        let pin = fs::OpenOptions::new().access_mode(0x200a0).share_mode(3)
            .custom_flags(0x02200000).open(parent).map_err(|e| e.to_string())?;
        // BY_HANDLE_FILE_INFORMATION already includes current attributes.
        // Keep the fresh path open/access check and both identity observations.
        let (identity, attributes) = directory_identity_and_attributes(&pin)?;
        if directory_identity(held)? != identity || attributes & 0x410 != 0x10 {
            return Err("output parent identity changed".into());
        }
        Ok(OutputTemp { inner: match direct {
            Some(target)=>crate::private_stage::create_direct_output(parent,&pin,target.file_name().ok_or("missing direct output leaf")?)?,
            None=>crate::private_stage::create_output(parent, &pin)?,
        } })
    }
    #[cfg(not(windows))] {
        let _ = (guards,direct);
        Ok(OutputTemp { inner: Some(tempfile::NamedTempFile::new_in(parent).map_err(|e| e.to_string())?) })
    }
}
// Explicit cleanup reports a failed private-temp deletion on every ordinary
// error/cancel path. Drop remains only a last-resort panic safeguard.
fn with_output_temp<T>(parent: &Path, guards: &CheckedDirectories,
    write_and_publish: impl FnOnce(&mut OutputTemp) -> Result<T, String>) -> Result<T, String> {
    with_output_temp_named(parent,guards,None,write_and_publish)
}
fn with_output_temp_named<T>(parent: &Path, guards: &CheckedDirectories, direct:Option<&Path>,
    write_and_publish: impl FnOnce(&mut OutputTemp)->Result<T,String>) -> Result<T,String> {
    let mut temp = output_temp_named(parent, guards, direct)?;
    let result = write_and_publish(&mut temp);
    match (result, temp.abort()) {
        (Ok(value), Ok(())) => Ok(value),
        (Err(reason), Ok(())) => Err(reason),
        (Ok(_), Err(cleanup)) => Err(cleanup),
        (Err(reason), Err(cleanup)) => Err(format!("{reason}; {cleanup}")),
    }
}
fn publish_output_recorded(temp:&mut OutputTemp,target:&Path,replace:bool,journal:Option<&PublicationJournal>)->Result<File,String>{
    #[cfg(windows)]
    if let Some(journal)=journal { return temp.inner.commit_owned(target,journal); }
    publish_output(temp,target,replace)
}
fn publish_output(temp: &mut OutputTemp, target: &Path, overwrite: bool) -> Result<File, String> {
    #[cfg(windows)]
    { temp.inner.commit_extraction(target, overwrite) }
    #[cfg(not(windows))] {
        let file = temp.inner.take().ok_or("output already published")?;
        let result = if overwrite { file.persist(target) } else { file.persist_noclobber(target) };
        match result {
            Ok(file) => Ok(file),
            Err(failed) => { temp.inner = Some(failed.file); Err(failed.error.to_string()) },
        }
    }
}

// Bounded publication is restricted to full, no-overwrite extraction. The entire
// stage has passed verification before entry. Rename/skip/overwrite retain their
// original serial ordering, including name-conflict resolution.
#[cfg(test)]
fn publish_small_files_parallel(
    entries: &[&Entry],
    dest: &Path,
    stage: &Path,
    ctl: &JobControl,
    guards: &mut CheckedDirectories,
) -> Result<usize, String> {
    publish_staged_files_parallel(entries, dest, StagedContents::Disk(stage), ctl, guards, None, None, "error", None, None, None)
}
fn publication_workers(requested: Option<u32>, available: usize, files: usize) -> usize {
    // Keep the measured four-worker ceiling and honor a lower user limit.
    4.min(requested.unwrap_or(4) as usize).min(available).min(files).max(1)
}
fn direct_memory_publication(direct_claim: bool, exclusive_claim: bool,
    has_journal: bool, policy: &str, memory: bool) -> bool {
    direct_claim && exclusive_claim && has_journal && policy == "error" && memory
}
// Parent IDs are dense and assigned in first-appearance order during the
// existing preparation pass. Queue only nonempty groups: uneven group lengths
// still take O(files + parents) work, with no per-file path clones here.
fn round_robin_publication_order(parent_ids: &[usize]) -> Vec<usize> {
    let mut groups = (0..parent_ids.iter().max().map_or(0, |id| id + 1))
        .map(|_| Vec::new()).collect::<Vec<_>>();
    for (index, &parent) in parent_ids.iter().enumerate() { groups[parent].push(index); }
    let mut active = groups.iter().filter(|group| !group.is_empty())
        .map(|group| group.iter()).collect::<std::collections::VecDeque<_>>();
    let mut order = Vec::with_capacity(parent_ids.len());
    while let Some(mut group) = active.pop_front() {
        order.push(*group.next().expect("nonempty publication group"));
        if group.len() != 0 { active.push_back(group); }
    }
    order
}
#[test]
fn parent_round_robin_preserves_every_index_and_parent_order() {
    for (parents, expected) in [
        (vec![],vec![]), (vec![0,0,0],vec![0,1,2]),
        (vec![0,0,0,1,1,2],vec![0,3,5,1,4,2]),
        (vec![0,1,0,2,1,0],vec![0,1,3,2,4,5]),
    ] {
        let order = round_robin_publication_order(&parents);
        assert_eq!(order, expected);
        let mut indices = order.clone(); indices.sort_unstable();
        assert_eq!(indices, (0..parents.len()).collect::<Vec<_>>());
        for &parent in &parents {
            assert_eq!(order.iter().copied().filter(|&i| parents[i] == parent).collect::<Vec<_>>(),
                (0..parents.len()).filter(|&i| parents[i] == parent).collect::<Vec<_>>());
        }
    }
}
#[test]
fn parent_round_robin_requires_owned_direct_memory_error_publication() {
    assert!(direct_memory_publication(true,true,true,"error",true));
    assert!(!direct_memory_publication(false,true,true,"error",true));
    assert!(!direct_memory_publication(true,false,true,"error",true));
    assert!(!direct_memory_publication(true,true,false,"error",true));
    assert!(!direct_memory_publication(true,true,true,"error",false));
    for policy in ["skip","overwrite","rename"] {
        assert!(!direct_memory_publication(true,true,true,policy,true));
    }
}
#[test]
fn publication_respects_explicit_limits_without_raising_the_default() {
    assert_eq!(publication_workers(None, 32, 6000), 4);
    assert_eq!(publication_workers(Some(32), 32, 6000), 4);
    assert_eq!(publication_workers(Some(1), 32, 6000), 1);
    assert_eq!(publication_workers(Some(2), 32, 6000), 2);
    assert_eq!(publication_workers(Some(3), 32, 6000), 3);
    assert_eq!(publication_workers(None, 2, 6000), 2);
    assert_eq!(publication_workers(None, 32, 1), 1);
}
fn publish_staged_files_parallel(
    entries: &[&Entry],
    dest: &Path,
    stage: StagedContents<'_>,
    ctl: &JobControl,
    guards: &mut CheckedDirectories,
    zone: Option<&crate::motw::ZoneIdentifier>,journal:Option<&PublicationJournal>, policy: &str,
    requested_threads: Option<u32>,
    password_evidence: Option<&ExtractionPasswordUse>,
    options: Option<&EngineOptions>,
) -> Result<usize, String> {
    use std::sync::atomic::AtomicUsize;
    for e in entries.iter().filter(|e| e.is_dir) {
        ctl.check()?;
        let target = dest.join(validate_name(&e.name)?);
        guards.check(&target)?;
        guards.create_dirs(&target)?;
    }
    let files = entries
        .iter()
        .copied()
        .filter(|e| !e.is_dir)
        .collect::<Vec<_>>();
    #[cfg(windows)]
    let direct = direct_memory_publication(guards.direct_memory_claim, guards.exclusive_claim,
        journal.is_some(), policy, matches!(stage,StagedContents::Memory(_)));
    #[cfg(not(windows))]
    let direct = false;
    let mut parent_ids = direct.then(|| Vec::with_capacity(files.len()));
    let mut parents = HashMap::new();
    for entry in &files {
        ctl.check()?;
        let target = dest.join(validate_name(&entry.name)?);
        let parent = target.parent().ok_or("missing output directory")?;
        let next_parent = parents.len();
        let group = *parents.entry(parent.to_path_buf()).or_insert(next_parent);
        if let Some(ids) = &mut parent_ids { ids.push(group); }
        if group == next_parent {
            guards.check(parent)?;
            if !guards.pinned(parent) {
                guards.create_dirs(parent)?;
            }
            guards.allow_publication(parent)?;
        }
    }
    let dispatch_order = parent_ids.as_deref().map(round_robin_publication_order);
    #[cfg(not(windows))]
    let move_noop = false;
    let prepared_guards: &CheckedDirectories = guards;
    let next = AtomicUsize::new(0);
    let skipped = AtomicUsize::new(0);
    let publish_progress = Mutex::new((0usize, 0u64));
    let bytes_total = (policy != "skip").then(|| files.iter().try_fold(0u64, |sum, entry| {
        entry.size_known.then(|| sum.checked_add(entry.size)).flatten()
    })).flatten();
    ctl.report_files("publishing-files", "", 0, files.len(), bytes_total.map(|_| 0), bytes_total);
    let progress = |entry: &Entry| {
        let mut tally = publish_progress.lock().unwrap_or_else(|e| e.into_inner());
        tally.0 += 1;
        if bytes_total.is_some() { tally.1 += entry.size; }
        if tally.0 == 1 || tally.0 == files.len() || tally.0 % 64 == 0 {
            ctl.report_files("publishing-files", &entry.name, tally.0, files.len(),
                bytes_total.map(|_| tally.1), bytes_total);
        }
    };
    let stopped = AtomicBool::new(false);
    let first_error = Mutex::new(None::<String>);
    let workers = publication_workers(requested_threads,
        std::thread::available_parallelism().map_or(1, |n| n.get()), files.len());
    std::thread::scope(|scope| {
        let mut handles = Vec::new();
        for _ in 0..workers {
            let files = &files;
            let dispatch_order = &dispatch_order;
            let next = &next;
            let skipped = &skipped;
            let progress = &progress;
            let stopped = &stopped;
            let first_error = &first_error;
            handles.push(scope.spawn(move || {
                let outcome = std::panic::catch_unwind(std::panic::AssertUnwindSafe(
                    || -> Result<(), String> {
                        let mut buffer = Vec::new();
                        while !stopped.load(Ordering::Acquire) {
                            ctl.check()?;
                            let index = next.fetch_add(1, Ordering::Relaxed);
                            if index >= files.len() { break; }
                            let index = dispatch_order.as_ref().map_or(index, |order| order[index]);
                            let entry = files[index];
                            let relative = validate_name(&entry.name)?;
                            let target = dest.join(&relative);
                            let parent = target.parent().ok_or("missing output directory")?;
                            // Retain early collision detection plus atomic noclobber.
                            if choose_target_checked(target.clone(), policy, &mut |p| {
                                prepared_guards.check_prepared(p)
                            })?.is_none() {
                                if let Some(report) = options.and_then(|o| o.extraction_outcomes.as_deref()) { report.record(&entry.name, &target, None); }
                                skipped.fetch_add(1, Ordering::Relaxed);
                                progress(entry);
                                continue;
                            }
                            // The next call immediately checks this exact parent in
                            // output_temp_named, before opening/creating anything.
                            // Avoid repeating the same ancestor walk with no intervening IO.
                            let committed = with_output_temp_named(parent, prepared_guards, direct.then_some(target.as_path()), |temp| {
                                if !stage.write_to(&relative, temp.as_file_mut(), &mut buffer, entry.size_known.then_some(entry.size), || {
                                    ctl.check()?;
                                    Ok(!stopped.load(Ordering::Acquire))
                                })? { return Ok(false); }
                                crate::motw::apply_to_file(temp.as_file(), zone)?;
                                restore_open_file_metadata(temp.as_file(), entry)?;
                                ctl.check()?;
                                if stopped.load(Ordering::Acquire) { return Ok(false); }
                                prepared_guards.check_prepared(&target)?;
                                let replace = policy == "overwrite"
                                    && options.map(|o| replace_target(&target, o)).transpose()?.unwrap_or(true);
                                drop(publish_output_recorded(temp, &target, replace,journal)?);
                                Ok(true)
                            })?;
                            if !committed { return Ok(()); }
                            confirm_encrypted_output(entry, password_evidence);
                            progress(entry);
                        }
                        Ok(())
                    },
                ));
                let error = match outcome {
                    Ok(Err(e)) => Some(e),
                    Err(_) => Some("output publication worker failed".into()),
                    _ => None,
                };
                if let Some(error) = error {
                    let mut first = first_error.lock().unwrap_or_else(|e| e.into_inner());
                    if first.is_none() {
                        *first = Some(error);
                    }
                    stopped.store(true, Ordering::Release);
                }
            }));
        }
        // Never return or release guards/stage while an output worker is alive.
        for handle in handles {
            let _ = handle.join();
        }
    });
    let committed = publish_progress.into_inner().unwrap_or_else(|e| e.into_inner()).0
        .saturating_sub(skipped.load(Ordering::Relaxed));
    let result = first_error.into_inner().unwrap_or_else(|e| e.into_inner()).map_or_else(|| ctl.check(), Err);
    if result.is_err() && journal.is_none() && committed != 0 {
        ctl.report_partial(dest, committed, false);
    }
    result.map(|_| committed)
}

pub fn extract_with_control(
    path: &str,
    dest: &str,
    opts: &EngineOptions,
    ctl: &JobControl,
) -> Result<usize, String> {
    let mut o = opts.clone();
    o.control = Some(ctl.clone());
    extract(path, dest, &o)
}
fn test_raw(path: &str, opts: &EngineOptions) -> Result<(), String> {
    let policy = crate::machine_policy::scope();
    let ctl = control(opts);
    ctl.check()?;
    ctl.set("testing", None, "Checking archive integrity");
    let mut a = base("t", opts)?;
    let source_path = absolute(path)?;
    let mut source_guard = crate::engine_stream::pin(&source_path)?;
    #[cfg(nana_selected_worker)]
    if let Some(plan) = rar15_stored::Plan::prepare(&source_path, &mut source_guard, opts, &ctl)? {
        let (entries, _) = list_raw_with_source(path, opts, &mut source_guard)?;
        plan.verify_manifest(&entries)?;
        ctl.set("testing", None, "Checking archive integrity");
        plan.test(&source_guard, &ctl)?;
        policy.unchanged()?;
        ctl.set("complete", Some(100), "Archive integrity verified");
        return Ok(());
    }
    if verified_empty_zip(path, opts, &mut source_guard, &ctl)? {
        ctl.set("complete", Some(100), "Archive integrity verified");
        return Ok(());
    }
    #[cfg(nana_selected_worker)]
    if selected_worker::full_worker::try_parallel_zip_test(path, &mut source_guard, opts, &ctl)? {
        ctl.check()?;
        policy.unchanged()?;
        ctl.set("complete", Some(100), "Archive integrity verified");
        return Ok(());
    }
    let probe = if crate::stream_formats::raw_format(path).is_none() && policy.handler_may_be_enabled("ZealFS") && has_zealfs_handler(&executable()?) {
        Some(crate::zealfs_guard::SourceProbe::read(&mut *source_guard)?)
    } else { None };
    if let Some(format) = crate::stream_formats::raw_format(path) {
        crate::stream_formats::validate_raw_options(opts)?;
        let source = absolute(path)?;
        if policy.restricted() {
            list_raw_with_source(path, opts, &mut source_guard)?;
            ctl.set("testing", None, "Checking archive integrity");
        }
        crate::engine_stream::validate_frame_bounds(&source, format, opts)?;
        if crate::engine_stream::decode_native(&source, format, opts, None, &mut |_| Ok(()))? {
            ctl.set("complete", Some(100), "Archive integrity verified");
            return Ok(());
        }
        a.push(format!("-t{format}"));
    }
    a.extend(["--".into(), absolute(path)?.display().to_string()]);
    if let Some(probe) = probe.filter(|p| p.is_candidate()) {
        let result = run_with_zealfs(&a, None, opts, None)?;
        let kind = crate::zealfs_guard::first_type(&result)?;
        if kind.eq_ignore_ascii_case("ZealFS") || kind == "Split" {
            let (headers, _) = crate::zealfs_guard::header_payload(&result, false)?;
            let image = crate::zealfs_guard::check(&headers, &mut source_guard, &probe)?;
            if policy.restricted() && image.is_some_and(|image| image.entries.iter().any(|e| e.name.contains('/'))) {
                // The official test exit alone cannot prove all nested items were visited.
                list_raw_with_source(path, opts, &mut source_guard)?;
            }
            policy.unchanged()?;
        }
        if !kind.eq_ignore_ascii_case("ZealFS") { run(&a, None, opts, None)?; }
    } else { run(&a, None, opts, None)?; }
    drop(source_guard);
    ctl.set("complete", Some(100), "Archive integrity verified");
    Ok(())
}
pub fn test_with_control(path: &str, opts: &EngineOptions, ctl: &JobControl) -> Result<(), String> {
    let mut o = opts.clone();
    o.control = Some(ctl.clone());
    test(path, &o)
}
// Source directories belong to the user, not this operation. These strong
// handles exist ONLY for one input_paths preflight and are released before any
// encoder runs. They do not provide a snapshot across validation/encoding.
#[cfg(windows)]
struct SourceValidationGuards {
    zip_hint: Option<zip_threads::Batch>,
    held: std::collections::HashMap<PathBuf, File>,
    limit: usize,
}
#[cfg(windows)]
impl SourceValidationGuards {
    fn new() -> Self {
        Self {
            held: std::collections::HashMap::new(),
            limit: 4096,
            zip_hint: None,
        }
    }
    fn pin_directory(&mut self, path: &Path) -> Result<bool, String> {
        use std::os::windows::fs::OpenOptionsExt;
        if self.held.contains_key(path) {
            return Ok(true);
        }
        if self.held.len() >= self.limit {
            return Ok(false);
        }
        let handle = match fs::OpenOptions::new()
            .access_mode(0x81)
            .share_mode(1)
            .custom_flags(0x02200000)
            .open(path)
        {
            Ok(handle) => handle,
            Err(_) => return Ok(false),
        };
        let attrs = directory_attributes(&handle)?;
        if attrs & 0x400 != 0 {
            return Err(format!(
                "linked input directory rejected: {}",
                path.display()
            ));
        }
        if attrs & 0x10 == 0 {
            return Ok(false);
        }
        self.held.insert(path.to_path_buf(), handle);
        Ok(true)
    }
    fn validate(&mut self, path: &Path) -> Result<(), String> {
        // Unusual namespaces and every unpinnable branch retain the complete
        // original ancestor walk; never treat an unsuccessful pin as a cache hit.
        if attribute_query_path(path).is_none() {
            self.zip_hint = None;
            return validate_tree(path);
        }
        for parent in path
            .ancestors()
            .skip(1)
            .collect::<Vec<_>>()
            .into_iter()
            .rev()
        {
            if !self.pin_directory(parent)? {
                self.zip_hint = None;
                return validate_tree(path);
            }
        }
        self.validate_child(path)
    }
    // Only called after the full ancestor chain is strongly pinned, including
    // recursive calls below. Never reuse directory enumeration's cached metadata.
    fn validate_child(&mut self, path: &Path) -> Result<(), String> {
        let mut leaves = Vec::new();
        self.collect_checked(path, &mut leaves)?;
        Self::validate_leaves(&leaves)
    }
    fn validate_leaves(leaves: &[PathBuf]) -> Result<(), String> {
        // Directory pins remain owned by self until every scoped worker joins.
        // Enumeration only schedules work; each leaf receives a new OS query.
        let workers = if leaves.len() >= 512 {
            std::thread::available_parallelism().map(|n| n.get()).unwrap_or(1).min(4)
        } else { 1 };
        std::thread::scope(|scope| {
            let mut handles = Vec::new();
            for chunk in leaves.chunks(leaves.len().div_ceil(workers).max(1)) {
                handles.push(scope.spawn(move || {
                    for path in chunk {
                        match fresh_path_attributes(path) {
                            Some(attrs) if attrs & 0x400 != 0 => return Err(format!("linked input path rejected: {}",path.display())),
                            Some(attrs) if attrs & 0x10 == 0 => (),
                            // A file may have become a directory since enumeration.
                            // Rewalk the entire branch, never trust the old type.
                            _ => {
                                // Unlike output validation, source validation must
                                // fail if an enumerated input has disappeared.
                                fs::symlink_metadata(path).map_err(|e|e.to_string())?;
                                validate_tree(path)?;
                            },
                        }
                    }
                    Ok(())
                }));
            }
            let mut first_error = None;
            for handle in handles {
                let result = handle.join().unwrap_or_else(|_|Err("source validation worker failed".into()));
                if let Err(error) = result { if first_error.is_none() {first_error=Some(error);} }
            }
            first_error.map_or(Ok(()), Err)
        })
    }
    fn collect_checked(&mut self, path: &Path, leaves: &mut Vec<PathBuf>) -> Result<(), String> {
        let attrs = match fresh_path_attributes(path) {
            Some(attrs) => attrs,
            None => {
                // Unsupported namespace/query failure keeps the original walk.
                fs::symlink_metadata(path).map_err(|e|e.to_string())?;
                self.zip_hint = None;
                return validate_tree(path);
            }
        };
        if attrs & 0x400 != 0 {
            return Err(format!("linked input path rejected: {}", path.display()));
        }
        if attrs & 0x10 != 0 {
            // Recheck the opened directory itself after the path metadata read:
            // an intervening replacement must not turn into a trusted reparse.
            if !self.pin_directory(path)? {
                self.zip_hint = None;
                return validate_tree(path);
            }
            for entry in fs::read_dir(path).map_err(|e| e.to_string())? {
                let entry = entry.map_err(|e| e.to_string())?;
                if entry.file_type().map_err(|e|e.to_string())?.is_dir() {
                    self.collect_checked(&entry.path(), leaves)?;
                } else {
                    // Windows supplies metadata with the directory entry. This
                    // optional hint never replaces the fresh validation below.
                    zip_threads::observe(&mut self.zip_hint, || entry.metadata());
                    leaves.push(entry.path());
                    // Bound retained paths even for very large source trees.
                    if leaves.len() == 4096 {
                        Self::validate_leaves(leaves)?;
                        leaves.clear();
                    }
                }
            }
        } else {
            zip_threads::Batch::direct(&mut self.zip_hint, path);
        }
        Ok(())
    }
}

fn checked_input_roots(inputs: &[String]) -> Result<Vec<PathBuf>, String> {
    projected_roots(inputs, &[])
}

fn projected_roots(inputs: &[String], aliases: &[String]) -> Result<Vec<PathBuf>, String> {
    input_aliases::validate(inputs, aliases)?;
    if inputs.is_empty() {
        return Err("no input files".into());
    }
    let mut result = Vec::new();
    let mut names = HashSet::new();
    for src in inputs {
        let p = absolute(src)?;
        no_links(&p)?;
        if !p.exists() {
            return Err(format!("input missing: {src}"));
        }
        let name = p
            .file_name()
            .ok_or("cannot archive filesystem root")?
            .to_string_lossy()
            .to_lowercase();
        if aliases.is_empty() && !names.insert(name) {
            return Err("input root filenames collide".into());
        }
        result.push(p)
    }
    Ok(result)
}

fn input_paths(inputs: &[String]) -> Result<Vec<PathBuf>, String> {
    preflight_paths(inputs, None).map(|(paths, _)| paths)
}

fn preflight_paths(inputs: &[String], hint: Option<zip_threads::Batch>) -> Result<(Vec<PathBuf>, bool), String> {
    let _timer = PhaseTimer::new("input-preflight");
    let paths = checked_input_roots(inputs)?;
    #[cfg(windows)]
    let mut source_guards = SourceValidationGuards::new();
    #[cfg(windows)]
    { source_guards.zip_hint = hint; }
    #[cfg(not(windows))]
    let _ = hint;
    for path in &paths {
        #[cfg(windows)]
        source_guards.validate(path)?;
        #[cfg(not(windows))]
        validate_tree(path)?;
    }
    #[cfg(windows)]
    let serial = source_guards.zip_hint.is_some_and(|batch| batch.serial());
    #[cfg(not(windows))]
    let serial = false;
    Ok((paths, serial))
}
fn validate_tree(path: &Path) -> Result<(), String> {
    no_links(path)?;
    if path.is_dir() {
        for e in fs::read_dir(path).map_err(|e| e.to_string())? {
            validate_tree(&e.map_err(|e| e.to_string())?.path())?
        }
    }
    Ok(())
}
fn reject_output_in_inputs(parent: &Path, inputs: &[PathBuf]) -> Result<(), String> {
    // Resolve before mkdir: a rejected output must not add folders to a source.
    let existing = parent
        .ancestors()
        .find(|path| path.exists())
        .ok_or("output parent has no existing ancestor")?;
    let parent = fs::canonicalize(existing).map_err(|e| e.to_string())?;
    for input in inputs {
        if input.is_dir() && parent.starts_with(fs::canonicalize(input).map_err(|e| e.to_string())?)
        {
            return Err("output archive must be outside its input directories".into());
        }
    }
    Ok(())
}

fn compression(args: &mut Vec<String>, format: &str, opts: &EngineOptions) -> Result<(), String> {
    if !["zip", "7z", "tar", "gzip", "bzip2", "xz", "wim", "sfx", "brotli", "lz4", "lz5", "lizard", "zstd"].contains(&format) {
        return Err("unsupported output format".into());
    }
    if opts.password.is_some() && !matches!(format, "zip" | "7z" | "sfx") {
        return Err("this format does not support passwords".into());
    }
    let method = opts
        .method
        .as_deref()
        .map(|s| s.trim().to_ascii_lowercase());
    let raw = crate::stream_formats::canonical_raw_format(format);
    if raw.is_some() { crate::stream_formats::validate_raw_options(opts)?; }
    let selected_method = if let Some(raw) = raw {
        if method.as_deref().is_some_and(|method| crate::stream_formats::canonical_raw_format(method) != Some(raw)) {
            return Err("compression method does not match the raw stream format".into());
        }
        Some(match raw {"brotli"=>"BROTLI","lz4"=>"LZ4","lz5"=>"LZ5","lizard"=>"LIZARD","zstd"=>"ZSTD",_=>unreachable!()})
    } else { match (format, method.as_deref()) {
        (_, None) => None,
        ("zip", Some("deflate")) => Some("Deflate"),
        ("zip", Some("deflate64")) => Some("Deflate64"),
        ("zip" | "7z", Some("zstd" | "zstandard")) => Some("ZSTD"),
        ("zip", Some("store" | "copy")) => Some("Copy"),
        ("zip", Some("bzip2")) => Some("BZip2"),
        ("zip", Some("lzma")) => Some("LZMA"),
        ("zip", Some("ppmd")) => Some("PPMd"),
        ("7z" | "sfx", Some("lzma2")) => Some("LZMA2"),
        ("7z" | "sfx", Some("lzma")) => Some("LZMA"),
        ("7z" | "sfx", Some("ppmd")) => Some("PPMd"),
        ("7z" | "sfx", Some("bzip2")) => Some("BZip2"),
        ("7z" | "sfx", Some("copy" | "store")) => Some("Copy"),
        ("7z", Some("brotli")) => Some("BROTLI"),
        ("7z", Some("lz4")) => Some("LZ4"),
        ("7z", Some("lz5")) => Some("LZ5"),
        ("7z", Some("lizard")) => Some("LIZARD"),
        ("7z", Some("kanzi")) => Some("KANZI"),
        _ => return Err(format!("compression method is unsupported for {format}")),
    }};
    let (minimum_level, maximum_level) = match selected_method {
        // NanaZip's native ZSTD codec maps application levels 0..9 to
        // {-3,-3,-1,1,3,6,10,16,19,22}; these are not direct ZSTD levels.
        Some("ZSTD") => (0, 9),
        Some("BROTLI") => (0, 11),
        Some("LZ4") => (1, 12),
        Some("LZ5") => (1, 15),
        Some("LIZARD") => (10, 49),
        _ => (0, 9),
    };
    if opts.level.is_some_and(|level| level < minimum_level || level > maximum_level) {
        return Err(format!("compression level must be {minimum_level}..={maximum_level} for this method"));
    }
    let extended_method = matches!(
        selected_method,
        Some("ZSTD" | "BROTLI" | "LZ4" | "LZ5" | "LIZARD" | "KANZI")
    );
    if extended_method
        && !executable()?
            .file_name()
            .is_some_and(|name| name == "NanaZip.Universal.Console.exe")
    {
        return Err("this compression method requires the bundled NanaZip engine".into());
    }
    let encryption = opts
        .encryption
        .as_deref()
        .map(|s| s.trim().to_ascii_lowercase());
    if encryption.is_some() && opts.password.is_none() {
        return Err("encryption requires a password".into());
    }
    let selected_encryption = match (format, encryption.as_deref()) {
        (_, None) => "AES256",
        ("zip", Some("zipcrypto")) => "ZipCrypto",
        ("zip", Some("aes128")) => "AES128",
        ("zip", Some("aes192")) => "AES192",
        ("zip" | "7z" | "sfx", Some("aes256")) => "AES256",
        _ => return Err(format!("encryption method is unsupported for {format}")),
    };
    // Match the pinned ZIP writer's IsSimpleAsciiString check.
    if selected_encryption == "ZipCrypto"
        && opts.password.as_deref().is_some_and(|password| {
            !password.bytes().all(|byte| (0x20..=0x7f).contains(&byte))
        })
    {
        return Err("ZipCrypto passwords must use ASCII characters from 0x20 to 0x7F. Use AES-256 for other passwords.".into());
    }
    if (opts.solid.is_some() || opts.header_encryption.is_some()) && !matches!(format, "7z" | "sfx")
    {
        return Err("solid and header encryption settings require 7z or SFX".into());
    }
    if opts.header_encryption == Some(true) && opts.password.is_none() {
        return Err("header encryption requires a password".into());
    }
    if let Some(bytes) = opts.dictionary_bytes {
        if !matches!(format, "7z" | "sfx")
            || !matches!(selected_method, None | Some("LZMA" | "LZMA2"))
        {
            return Err("dictionary size is supported for 7z/SFX LZMA or LZMA2".into());
        }
        if !(4096..=1024 * 1024 * 1024).contains(&bytes) {
            return Err("dictionary size must be between 4 KiB and 1 GiB".into());
        }
        args.push(format!("-md={bytes}b"));
    }
    args.extend(compression_parameters::switches(format, opts)?);
    args.extend(compression_times::switches(format, opts)?);
    if opts.solid_block_bytes.is_none() {
        if let Some(solid) = opts.solid {
            args.push(format!("-ms={}", if solid { "on" } else { "off" }));
        }
    }
    args.push(format!("-t{}", if format == "sfx" { "7z" } else { format }));
    args.push("-sse".into());
    if let Some(n) = opts.threads {
        args.push(format!("-mmt={n}"));
    }
    if let Some(l) = opts.level {
        args.push(format!("-mx={l}"));
    }
    if let Some(method) = selected_method.filter(|_| raw.is_none()) {
        args.push(format!(
            "{}={method}",
            if format == "zip" { "-mm" } else { "-m0" }
        ));
    }
    if let Some(n) = opts.volume_bytes {
        args.push(format!("-v{n}b"));
    }
    if opts.password.is_some() {
        if format == "zip" {
            args.push(format!("-mem={selected_encryption}"));
        } else {
            args.push(format!(
                "-mhe={}",
                if opts.header_encryption.unwrap_or(true) {
                    "on"
                } else {
                    "off"
                }
            ));
        }
    }
    if format == "sfx" {
        let stub = sfx_stub()?;
        args.push(format!("-sfx{}", stub.display()));
    }
    Ok(())
}

pub fn create(
    out: &str,
    inputs: &[String],
    format: &str,
    opts: &EngineOptions,
) -> Result<Vec<String>, String> {
    if opts.preserve_input_atime && !matches!(format,"zip"|"7z"|"sfx"){return Err("此格式尚未覆盖输入访问时间保护，未创建输出".into());}
    compression_parameters::switches(format, opts)?;
    compression_times::validate(format, opts)?;
    let policy = crate::machine_policy::scope();
    if policy.restricted() && matches!(format, "zipx" | "sfx" | "iso" | "lzh") {
        return Err(format!("{format} creation uses a separate writer and is unavailable under NanaZip machine format policy"));
    }
    let _timer = PhaseTimer::new("create-total");
    let projected = !opts.input_aliases.is_empty();
    if projected {
        if !cfg!(windows) || policy.restricted() || !matches!(format,
            "zip"|"7z"|"sfx"|"tar"|"tgz"|"tar.gz"|"tbz2"|"tar.bz2"|"txz"|"tar.xz"|"tzst"|"tar.zst"|"tar.zstd"
        ) {
            return Err("当前格式或策略不支持修改包内名称，请选择分别压缩。".into());
        }
        input_aliases::validate(inputs, &opts.input_aliases)?;
    }
    let raw_format = crate::stream_formats::canonical_raw_format(format);
    let format = raw_format.unwrap_or(format);
    if raw_format.is_some() {
        crate::stream_formats::validate_raw_options(opts)?;
        if crate::stream_formats::raw_format(out) != raw_format {
            return Err("raw stream filename extension must match its format".into());
        }
    }
    if opts.volume_bytes.is_some() {
        compression_outputs::require_free_volume_base(&absolute(out)?, &control(opts))?;
    }
    if format == "zipx" {
        return create_libarchive(out, inputs, format, opts);
    }
    let tar_codec = match format {
        "tgz" | "tar.gz" => Some("gzip"),
        "tbz2" | "tar.bz2" => Some("bzip2"),
        "txz" | "tar.xz" => Some("xz"),
        "tzst" | "tar.zst" | "tar.zstd" => Some("zstd"),
        _ => None,
    };
    if let Some(codec) = tar_codec {
        if opts.password.is_some() || opts.volume_bytes.is_some() {
            return Err("compressed TAR does not support password or split creation".into());
        }
        control(opts).check()?;
        // Check final-output containment against the original roots. The TAR
        // creation below validates every descendant immediately before use.
        let paths = projected_roots(inputs, &opts.input_aliases)?;
        let output = absolute(out)?;
        no_links(&output)?;
        reject_output_in_inputs(output.parent().ok_or("output has no parent")?, &paths)?;
        if let Some(result) = compressed_tar::create_stream(&output, inputs, codec, opts)? {
            return Ok(result);
        }
        let temp = tempfile::tempdir().map_err(|e| e.to_string())?;
        let tar = temp.path().join("contents.tar").display().to_string();
        // Neither the intermediate TAR nor the canonical zstd frame is a
        // public result. Only the outermost writer can record a publication.
        let mut stream = opts.clone();
        #[cfg(windows)]
        let capture = stream.creation_capture.take();
        create(&tar, inputs, "tar", &stream)?;
        // The second writer takes only the intermediate TAR, never original aliases.
        stream.input_aliases.clear();
        if codec == "zstd" {
            // Stage the frame under the raw encoder's canonical .zst suffix.
            let parent = output.parent().ok_or("output has no parent")?;
            fs::create_dir_all(parent).map_err(|e| e.to_string())?;
            let stage = tempfile::tempdir_in(parent).map_err(|e| e.to_string())?;
            let frame = stage.path().join("contents.zst");
            create(frame.to_str().ok_or("invalid temporary path")?, &[tar], codec, &stream)?;
            policy.validate_output()?;
            return compression_outputs::publish(&[(frame, output)], &control(opts), false);
        }
        #[cfg(windows)]
        { stream.creation_capture = capture; }
        return create(out, &[tar], codec, &stream);
    }
    let ctl = control(opts);
    ctl.check()?;
    #[cfg(nana_selected_worker)]
    if !projected && (selected_worker::create_zip::eligible(format, inputs, opts)
        || selected_worker::create_zip::eligible_7z(format, inputs, opts))
        && selected_worker::create_zip::try_create_format(out, inputs, format, opts, &ctl)? {
        if PhaseTimer::enabled() { eprintln!("OA_CREATE_WORKER status=complete"); }
        ctl.set("complete",Some(100),"Archive created");
        return Ok(vec![absolute(out)?.display().to_string()]);
    }
    let snapshot = opts.store_atime == Some(true) || opts.preserve_input_atime || projected;
    let (paths, serial) = if snapshot {
        (projected_roots(inputs, &opts.input_aliases)?, false)
    } else {
        preflight_paths(inputs, zip_threads::Batch::candidate(format, opts, inputs.len()))?
    };
    let out = absolute(out)?;
    no_links(&out)?;
    if out.exists() {
        return Err("output archive already exists; use update to modify it".into());
    }
    if (raw_format.is_some() || matches!(format, "gzip" | "bzip2" | "xz")) && (paths.len() != 1 || !paths[0].is_file()) {
        return Err("single-stream format requires exactly one regular file; create a TAR first for multiple files".into());
    }
    let parent = out.parent().ok_or("output has no parent")?;
    reject_output_in_inputs(parent, &paths)?;
    fs::create_dir_all(parent).map_err(|e| e.to_string())?;
    reject_output_in_inputs(parent, &paths)?;
    let temp = tempfile::tempdir_in(parent).map_err(|e| e.to_string())?;
    let staged = temp
        .path()
        .join(out.file_name().ok_or("output has no filename")?);
    #[cfg(windows)]
    let input_stage=if snapshot && format != "tar" {Some(create_input::prepare(&paths,parent,opts,&ctl)?)}else{None};
    #[cfg(windows)]
    let paths=input_stage.as_ref().map(|s|s.roots.clone()).unwrap_or(paths);
    #[cfg(windows)]
    if format == "tar" {
        let mut tar_opts = opts.clone();
        tar_opts.volume_bytes = None;
        ctl.set("compressing", None, "Creating TAR archive");
        let output = File::create(&staged).map_err(|error| error.to_string())?;
        tar_paths::encode_tar_output(&paths, &tar_opts, output, parent)?;
        ctl.check()?;
        policy.validate_output()?;
        let result = if let Some(bytes) = opts.volume_bytes {
            compression_outputs::require_free_volume_base(&out, &ctl)?;
            create_input::split_and_publish(&staged, Some(temp), &out, bytes, opts, &ctl)?
        } else {
            compression_outputs::publish(&[(staged, out)], &ctl, false)?
        };
        ctl.set("complete", Some(100), "Archive created");
        return Ok(result);
    }
    let mut a = base("a", opts)?;
    compression(&mut a, format, opts)?;
    if serial { a.push("-mmt=1".into()); }
    a.push("--".into());
    a.push(staged.display().to_string());
    a.extend(paths.iter().map(|p| p.display().to_string()));
    ctl.set("compressing", None, "Creating archive");
    #[cfg(windows)]
    if let Some(stage)=&input_stage {stage.trace_root("pre_run")?;}
    #[cfg(nana_selected_worker)]
    if let Some(stage)=&input_stage {
        let mut encoder_options=opts.clone();encoder_options.volume_bytes=None;
        selected_worker::create_zip::create_from_snapshot(&staged,stage,format,&encoder_options,&ctl)?;
    } else {run(&a,None,opts,None)?;}
    #[cfg(not(nana_selected_worker))]
    { if input_stage.is_some() {return Err("snapshot writer is unavailable in this build".into());} run(&a,None,opts,None)?; }
    #[cfg(windows)]
    if let Some(stage)=&input_stage {stage.trace_root("post_run")?;}
    #[cfg(windows)]
    if let Some(stage)=&input_stage {stage.verify(&ctl)?;}
    ctl.check()?;
    #[cfg(windows)]
    if input_stage.is_some() {
        if let Some(bytes)=opts.volume_bytes {
            compression_outputs::require_free_volume_base(&out, &ctl)?;
            let result=create_input::split_and_publish(&staged,None,&out,bytes,opts,&ctl)?;
            ctl.set("complete",Some(100),"Archive created");
            return Ok(result);
        }
    }
    let mut produced = fs::read_dir(temp.path())
        .map_err(|e| e.to_string())?
        .map(|e| e.map(|e| e.path()).map_err(|e| e.to_string()))
        .collect::<Result<Vec<_>, _>>()?;
    produced.sort();
    if produced.is_empty() {
        return Err("engine produced no archive".into());
    }
    if opts.volume_bytes.is_some() {
        compression_outputs::require_free_volume_base(&out, &ctl)?;
    }
    for p in &produced {
        let target = parent.join(p.file_name().unwrap());
        no_links(&target)?;
        if target.exists() {
            return Err(format!("output exists: {}", target.display()));
        }
    }
    let outputs = produced.into_iter().map(|part| {
        let target = parent.join(part.file_name().unwrap());
        (part, target)
    }).collect::<Vec<_>>();
    let mut result = compression_outputs::publish(
        &outputs, &ctl, opts.archive_timestamp == ArchiveTimestamp::Latest,
    )?;
    if opts.volume_bytes.is_some() {
        compression_outputs::order_volume_receipt(&mut result);
    }
    ctl.set("complete", Some(100), "Archive created");
    Ok(result)
}
pub fn create_with_control(
    out: &str,
    inputs: &[String],
    format: &str,
    opts: &EngineOptions,
    ctl: &JobControl,
) -> Result<Vec<String>, String> {
    let mut o = opts.clone();
    o.control = Some(ctl.clone());
    create(out, inputs, format, &o)
}
pub(crate) fn update_lock(path: &Path, ctl: &JobControl) -> Result<File, String> {
    use std::hash::{Hash, Hasher};
    let root = std::env::temp_dir().join("OpenBandiZip-locks");
    no_links(&root)?;
    fs::create_dir_all(&root).map_err(|e| e.to_string())?;
    let mut hash = std::collections::hash_map::DefaultHasher::new();
    fs::canonicalize(path)
        .map_err(|e| e.to_string())?
        .to_string_lossy()
        .to_lowercase()
        .hash(&mut hash);
    let path = root.join(format!("{:016x}.lock", hash.finish()));
    no_links(&path)?;
    let file = fs::OpenOptions::new()
        .read(true)
        .write(true)
        .create(true)
        .truncate(false)
        .open(path)
        .map_err(|e| e.to_string())?;
    loop {
        ctl.check()?;
        match file.try_lock() {
            Ok(()) => return Ok(file),
            Err(std::fs::TryLockError::WouldBlock) => thread::sleep(Duration::from_millis(40)),
            Err(std::fs::TryLockError::Error(e)) => return Err(e.to_string()),
        }
    }
}

// Index names once so a large selection does not repeatedly scan and normalize
// the archive. An implicit directory can be a source; rename targets retain
// their ASCII-insensitive collision check, including ambiguous existing names.
fn validate_update_names(mut names: Vec<String>, inputs: &[String], rename: bool) -> Result<(), String> {
    for name in &mut names {
        if name.contains('\\') {
            *name = name.replace('\\', "/");
        }
    }
    names.sort_unstable();
    for source in inputs.iter().step_by(if rename { 2 } else { 1 }) {
        let name = source.replace('\\', "/");
        if names.binary_search(&name).is_ok() { continue; }
        let prefix = format!("{}/", name.trim_end_matches('/'));
        let next = names.partition_point(|item| item < &prefix);
        if !names.get(next).is_some_and(|item| item.starts_with(&prefix)) {
            return Err(format!("archive entry not found: {source}"));
        }
    }
    if rename {
        let mut destinations: HashMap<String, Vec<&str>> = inputs.chunks_exact(2)
            .map(|pair| (pair[1].replace('\\', "/").to_ascii_lowercase(), Vec::new()))
            .collect();
        for name in &names {
            if let Some(matches) = destinations.get_mut(&name.to_ascii_lowercase()) {
                matches.push(name);
            }
        }
        for pair in inputs.chunks_exact(2) {
            let source = pair[0].replace('\\', "/");
            let target = pair[1].replace('\\', "/");
            let matches = &destinations[&target.to_ascii_lowercase()];
            // One existing match is safe only when changing that entry's own spelling.
            if !matches.is_empty() && !(matches.as_slice() == [source.as_str()] && source != target) {
                return Err(format!("rename destination exists: {}", pair[1]));
            }
        }
    }
    Ok(())
}

/// action: add, delete, rename (flat old/new pairs).
pub fn update(
    path: &str,
    action: &str,
    inputs: &[String],
    opts: &EngineOptions,
) -> Result<(), String> {
    update_impl(path, action, inputs, opts, None)
}

/// Compression dialog update. A nonempty destination projects input roots
/// into the chosen archive folder before applying the regular update rules.
#[cfg(windows)]
pub fn update_in_folder(path: &str, inputs: &[String], folder: &str, opts: &EngineOptions) -> Result<(), String> {
    if folder.is_empty() {
        return update(path, "add", inputs, opts);
    }
    let mut options = opts.clone();
    options.selected.clear();
    update_impl(path, "add", inputs, &options, Some(WorkspaceAdd { folder, export: None, compression: true }))
}

/// Counts the files and empty folders passed to the encoder, and the
/// conflicts skipped at projection boundaries. Only returned on success.
#[cfg(windows)]
pub(crate) struct WorkspaceUpdate {
    pub written: usize,
    pub skipped: usize,
}
#[cfg(not(windows))]
type WorkspaceUpdate = ();

/// File-workspace add: destination folder and conflict policy are explicit.
#[cfg(windows)]
pub fn archive_add(path: &str, inputs: &[String], folder: &str, opts: &EngineOptions) -> Result<(), String> {
    archive_add_with_report(path, inputs, folder, opts).map(|_| ())
}
#[cfg(windows)]
pub(crate) fn archive_add_with_report(
    path: &str,
    inputs: &[String],
    folder: &str,
    opts: &EngineOptions,
) -> Result<WorkspaceUpdate, String> {
    let mut options = opts.clone();
    options.selected.clear();
    let workspace = WorkspaceAdd { folder, export: None, compression: false };
    update_impl_with_move(path, "add", inputs, &options, Some(workspace), None)
}
#[cfg(windows)]
pub fn archive_move(path:&str,inputs:&[String],folder:&str,opts:&EngineOptions)->Result<archive_move::Report,String>{
    let mut options=opts.clone();options.selected.clear();let mut report=archive_move::Report::default();
    update_impl_with_move(path,"add",inputs,&options,Some(WorkspaceAdd{folder,export:None,compression:false}),Some(&mut report))?;
    Ok(report)
}
struct WorkspaceAdd<'a> {
    folder: &'a str,
    compression: bool,
    #[cfg(windows)]
    export: Option<archive_export::Export>,
}
#[cfg(windows)]
fn archive_import(
    path: &str,
    export: archive_export::Export,
    folder: &str,
    opts: &EngineOptions,
) -> Result<WorkspaceUpdate, String> {
    let roots = export.roots().to_vec();
    let mut options = opts.clone();
    options.selected.clear();
    let workspace = WorkspaceAdd { folder, export: Some(export), compression: false };
    update_impl_with_move(path, "add", &roots, &options, Some(workspace), None)
}

fn update_impl(path: &str, action: &str, inputs: &[String], opts: &EngineOptions, workspace: Option<WorkspaceAdd<'_>>) -> Result<(), String> {
    update_impl_with_move(path,action,inputs,opts,workspace,None).map(|_| ())
}
#[cfg(windows)]
type ArchiveMoveReport=archive_move::Report;
#[cfg(not(windows))]
type ArchiveMoveReport=();
fn update_impl_with_move(
    path: &str,
    action: &str,
    inputs: &[String],
    opts: &EngineOptions,
    workspace: Option<WorkspaceAdd<'_>>,
    mut move_report: Option<&mut ArchiveMoveReport>,
) -> Result<WorkspaceUpdate, String> {
    if compression_times::requested(opts) {return Err("时间保存选项仅用于新建压缩包".into());}

    let _policy = crate::machine_policy::scope();
    if workspace.as_ref().is_some_and(|workspace| !workspace.compression) && opts.update_mode != UpdateMode::Add {
        return Err("文件管理添加仅支持保留其他成员的添加模式".into());
    }
    if opts.volume_bytes.is_some() {
        return Err("updating split archives is unsupported".into());
    }
    if inputs.is_empty() {
        return Err("no update entries".into());
    }
    if opts.solid_block_bytes.is_some() || opts.word_size.is_some() {
        return Err("固实块和字长参数仅用于新建压缩包".into());
    }
    if action != "add" && opts.update_mode != UpdateMode::Add {
        return Err("更新模式仅适用于添加文件".into());
    }
    let command = match action {
        "add" => "a",
        "delete" => "d",
        "rename" => "rn",
        _ => return Err("unknown archive update action".into()),
    };
    if action == "rename" {
        if inputs.len() % 2 != 0 {
            return Err("rename requires old/new pairs".into());
        }
        for pair in inputs.chunks_exact(2) {
            validate_name(&pair[0])?;
            validate_new_member_name(&pair[1])?;
        }
    } else if action == "delete" {
        for name in inputs {
            validate_name(name)?;
        }
    }
    let locked_path = absolute(path)?;
    no_links(&locked_path)?;
    #[cfg(windows)]
    let sync_sources = if opts.reviewed_sync.is_some() {
        if action != "add" || opts.update_mode != UpdateMode::Sync { return Err("删除预览只适用于同步".into()); }
        let folder = workspace.as_ref().map_or("", |w| w.folder);
        Some(operation_preview::SyncSources::read(folder, inputs, opts)?)
    } else { None };
    let _archive_lock = update_lock(&locked_path, &control(opts))?;
    #[cfg(windows)]
    let source = edit_source::EditSource::open_controlled(&locked_path,&control(opts))?;
    #[cfg(windows)]
    source.check_review(opts)?;
    // Detect the original's encoding only while its identity is held. All
    // writers, including same-archive copy, must see the reviewed spellings.
    let detected = crate::operations::with_name_codepage(path, opts);
    let opts = detected.as_ref().unwrap_or(opts);
    let zip_layout = zip_volume_view::require_editable(&locked_path)?;
    let edit_tar = zip_layout.is_none() && locked_path.extension().is_some_and(|ext| ext.eq_ignore_ascii_case("tar"));
    let tar_layout = if edit_tar { tar_paths::edit_layout_if_tar(&locked_path, &control(opts))? } else { None };
    #[cfg(nana_selected_worker)]
    let mut verified_console = None;
    #[cfg(not(nana_selected_worker))]
    let _ = &zip_layout;
    let edit = if action != "add" {
        #[cfg(nana_selected_worker)]
        let existing = {
            // Stdout is sequential and can change how newly added members
            // compress. Prepare it only for edits that copy existing members.
            let eligible = opts.password.is_none() && opts.codepage.is_none()
                && opts.edit_receipt.is_none() && !_policy.restricted()
                && zip_layout.as_ref().is_some_and(|layout| !layout.zip64 && layout.entries < u16::MAX
                    && u64::from(layout.directory) + u64::from(layout.directory_size) == layout.end_record)
                && source.direct_zip(&locked_path)? && source.local_ntfs();
            if eligible {
                let program = executable()?;
                // Runtime identity and the source listing are independent
                // reads. Keep the verified runtime pins through writer exit.
                let (listed, proof) = thread::scope(|scope| {
                    let verify = thread::Builder::new().spawn_scoped(scope,
                        || owned_update::verified_bundled_nana_console(&program)).ok();
                    let listed = list_as_named(path, opts);
                    (listed, verify.and_then(|worker| worker.join().ok().flatten()))
                });
                let entries = listed?;
                if entries.iter().all(|entry| !entry.encrypted &&
                    (entry.is_dir || matches!(entry.method.as_str(), "Store" | "Deflate"))) {
                    verified_console = proof;
                }
                entries
            } else {
                list_as_named(path, opts)?
            }
        };
        #[cfg(not(nana_selected_worker))]
        let existing = list_as_named(path, opts)?;
        Some(edit_members::Plan::new(existing, inputs, action == "rename", &control(opts))?)
    } else { None };
    let inputs = edit.as_ref().map_or(inputs, |plan| plan.arguments.as_slice());
    let path = locked_path;
    no_links(&path)?;
    if !path.is_file() {
        return Err("archive not found".into());
    }
    let parent = path.parent().ok_or("missing archive parent")?;
    let protection = if action == "add" {
        Some(update_encryption::Protection::read(&path, opts)?)
    } else {
        None
    };
    #[cfg(windows)]
    let mut sync_review = if let (Some(revision), Some(sources)) = (&opts.reviewed_sync, sync_sources) {
        let before = &protection.as_ref().ok_or("缺少同步记录")?.1;
        let folder = workspace.as_ref().map_or("", |w| w.folder);
        let plan = operation_preview::sync_inventory(&path, &sources, opts, before)?;
        if &plan.revision != revision { return Err(operation_preview::STALE_SYNC.into()); }
        Some((folder.to_owned(), sources.revision, plan, Vec::new()))
    } else { None };
    #[cfg(windows)]
    let prepared = workspace.map(|workspace| {
        let (_, entries) = protection.as_ref().ok_or("archive import requires an add inventory")?;
        match workspace.export {
            Some(export) => archive_add::prepare_export(&path, export, workspace.folder, opts, Some(entries)),
            None if workspace.compression => archive_add::prepare_compression(&path, inputs, workspace.folder, opts, entries),
            None if move_report.is_some() => archive_add::prepare_move(&path, inputs, workspace.folder, opts, entries),
            None => archive_add::prepare(&path, inputs, workspace.folder, opts, entries),
        }
    }).transpose()?;
    #[cfg(nana_selected_worker)]
    let append_count = if prepared.is_none() && !opts.preserve_input_atime && opts.password.is_none()
        && opts.codepage.is_none() && opts.edit_receipt.is_none() && opts.update_mode == UpdateMode::Add
        && !_policy.restricted() {
        zip_layout.as_ref().filter(|layout| !layout.zip64 && layout.entries < u16::MAX
            && layout.directory_size <= 8 * 1024 * 1024
            && u64::from(layout.directory) + u64::from(layout.directory_size) == layout.end_record)
            .filter(|layout| protection.as_ref().is_some_and(|(_, entries)| entries.len() == usize::from(layout.entries)
                && entries.iter().all(|entry| !entry.encrypted && (entry.is_dir
                    || matches!(entry.method.as_str(), "Store" | "Deflate")))))
            .map(|layout| layout.entries)
    } else { None };
    let ordinary_names = || -> Result<Vec<String>,String> { Ok(if action == "add" {
        {
            let paths = input_paths(inputs)?;
            reject_output_in_inputs(parent, &paths)?;
            let original = fs::canonicalize(&path).map_err(|e| e.to_string())?;
            if paths
                .iter()
                .any(|p| fs::canonicalize(p).ok().as_ref() == Some(&original))
            {
                return Err("cannot add an archive to itself".into());
            }
            paths
                .iter()
                .map(|p| p.display().to_string())
                .collect::<Vec<_>>()
        }
    } else {
        inputs.to_vec()
    }) };
    #[cfg(windows)]
    let names = match &prepared { Some(p) => p.names.clone(), None => ordinary_names()? };
    #[cfg(not(windows))]
    let names = ordinary_names()?;
    #[cfg(windows)]
    let receipt = WorkspaceUpdate {
        written: names.len(),
        skipped: prepared.as_ref().map_or(0, |p| p.skipped),
    };
    #[cfg(not(windows))]
    let receipt = ();
    #[cfg(windows)]
    let tar_cwd = prepared.as_ref().map(|p| p.cwd.as_path());
    #[cfg(not(windows))]
    let tar_cwd = None;
    let addition = protection.as_ref().map(|(_, entries)|
        add_verify::Plan::new(entries, &names, tar_cwd, zip_layout.as_ref().map(|_| path.as_path()), opts)).transpose()?;
    let protection = protection.map(|(protection, _entries)| {
        #[cfg(windows)]
        if let Some((_, _, _, before)) = &mut sync_review { *before = _entries; }
        protection
    });
    #[cfg(windows)]
    if let Some(report)=move_report.as_deref_mut(){report.plan(prepared.as_ref().and_then(|p|p.proof.as_ref()).ok_or("missing archive move plan")?);}
    #[cfg(windows)]
    let move_noop=move_report.is_some() && prepared.as_ref().is_some_and(|p|p.names.is_empty() && p.proof.as_ref().is_some_and(|plan|plan.items.iter().any(|i|i.skipped.is_none())));
    #[cfg(windows)]
    if prepared.as_ref().is_some_and(|p| p.names.is_empty()) && !move_noop {
        control(opts).check()?;
        if let Some(report)=move_report.as_deref_mut(){report.summarize();}
        control(opts).set("complete", Some(100), "所有同名项目已跳过，压缩包未修改");
        return Ok(receipt);
    }
    #[cfg(windows)]
    let output = source.output()?;
    #[cfg(windows)]
    let staged = output.path().to_owned();
    #[cfg(not(windows))]
    let temp = tempfile::tempdir_in(parent).map_err(|e| e.to_string())?;
    #[cfg(not(windows))]
    let staged = temp.path().join(path.file_name().ok_or("missing archive filename")?);
    #[cfg(windows)]
    let direct = !move_noop && !addition.as_ref().is_some_and(add_verify::Plan::needs_private_copy)
        && source.direct_zip(&path)?;
    #[cfg(not(windows))]
    let direct = false;
    let mut a = base(command, opts)?;
    // The console silently drops a leading "./" from delete selectors unless
    // full path matching is requested. Use this only for member matching,
    // never for a filesystem read, addition or extraction.
    if action == "delete" && inputs.iter().any(|name| name.split('/').any(|part| part == ".")) {
        a.push("-spf".into());
    }
    if let Some(protection) = &protection {
        protection.add_switches(&mut a);
    }
    if action=="add" && opts.preserve_input_atime {
        a.push("-ssp".into());
        #[cfg(windows)]
        if prepared.is_none(){if let Some(report)=&opts.input_atime_report{report.lock().unwrap_or_else(|e|e.into_inner()).backend_best_effort=true;}}
    }
    let actions = if action == "add" && opts.update_mode != UpdateMode::Add {
        opts.update_mode.actions()
    } else { "" };
    if direct {
        a.extend(["-u-".to_owned(), format!("-u{actions}!{}", staged.display())]);
    } else {
        fs::copy(&path, &staged).map_err(|e| e.to_string())?;
        if let Some(plan) = &addition { plan.prepare(&staged, opts)?; }
        if !actions.is_empty() { a.push(format!("-u{actions}")); }
    }
    let tar_replacements = if let Some(layout) = tar_layout.as_ref().filter(|_| action == "add") {
        layout.replacements(&names, tar_cwd)?
    } else { HashSet::new() };
    let ctl = control(opts);
    ctl.set("updating", None, "Updating a temporary archive copy");
    #[cfg(nana_selected_worker)]
    let appended = if let Some(count) = append_count.filter(|_| direct && source.local_ntfs()) {
        selected_worker::zip_append::try_encode(&executable()?, source.pinned_archive(), &output, &names, count, &ctl)?
    } else { false };
    #[cfg(not(nana_selected_worker))]
    let appended = false;
    #[cfg(windows)]
    let _list = if appended { None } else { update_list::append(&mut a, if direct { &path } else { &staged }, names)? };
    #[cfg(not(windows))]
    {
        a.push("--".into());
        a.push(staged.display().to_string());
        a.extend(names);
    }
    #[cfg(windows)]
    let cwd = prepared.as_ref().map(|p| p.cwd.as_path());
    #[cfg(not(windows))]
    let cwd = None;
    if !move_noop && !appended {
        let program = executable()?;
        #[cfg(nana_selected_worker)]
        let disposable = direct && verified_console.as_ref().is_some_and(|verified| verified.exe == program);
        #[cfg(nana_selected_worker)]
        if disposable {
            a.splice(1..1, ["-so".into(), "-bso2".into()]);
        }
        #[cfg(nana_selected_worker)]
        let candidate = disposable.then(|| output.disposable_zip_candidate()).transpose()?;
        #[cfg(nana_selected_worker)]
        let stdout = candidate.as_ref().map(|file| file.writer()).transpose()?;
        #[cfg(not(nana_selected_worker))]
        let stdout = None;
        #[cfg(nana_selected_worker)]
        let lifetime = if direct { EngineLifetime::OwnedByCaller } else { EngineLifetime::Ordinary };
        #[cfg(not(nana_selected_worker))]
        let lifetime = EngineLifetime::Ordinary;
        let (log, _) = run_program_log_with_directory(program, &a, cwd, opts, stdout, false, false, None, None, lifetime)?;
        read_engine_output(log)?;
        #[cfg(nana_selected_worker)]
        if let Some(candidate) = candidate {
            candidate.finish()?;
        }
    }
    if let Some(original) = tar_layout.as_ref() {
        tar_paths::finish_edit(&staged, original, action, inputs, &tar_replacements, opts, &ctl)?;
    }
    #[cfg(test)]
    update_modes_tests::AFTER_ENGINE.with(|hook| {
        if let Some(run) = hook.borrow_mut().take() { run(&staged); }
    });
    // Move verifies every member again from the exact strongly held candidate
    // after private replacement, including CRC and imported-content SHA. Avoid
    // decoding it a second time here; ordinary Add keeps its existing checks.
    // Removing the last unambiguous UTF-8 name can change the implicit
    // encoding of every retained ZIP entry. Before the fast verifier or any
    // publication, compare the edited and freshly auto-detected projections.
    // ZIP contents can also carry other extensions (CBZ, JAR, ...).
    if zip_layout.is_some() || zip_volume_view::single_disk_record(
        &mut *crate::engine_stream::pin(&staged)?)?.is_some() {
        edit_verify::check_reopen_names(&staged, opts)?;
    }
    let verified_zip = move_report.is_none() && edit_verify::ordinary_zip_edit(&staged, opts, edit.as_ref())?;
    if move_report.is_none() && !verified_zip {
        test(staged.to_str().ok_or("invalid archive path")?, opts)?;
    }
    if let Some(protection) = &protection {
        let plan = addition.as_ref().ok_or("缺少更新目标核对记录，未修改压缩包")?;
        protection.verify(&staged, opts, plan)?;
    }
    if let Some(plan) = &addition {
        plan.verify(&staged, tar_layout.as_ref().map(|_| path.as_path()), opts)?;
    }
    #[cfg(windows)]
    if let Some((folder, source_revision, approved, before)) = &sync_review {
        operation_preview::verify_candidate(before, &staged, approved, opts)?;
        let now = operation_preview::SyncSources::read(folder, inputs, opts)?;
        if &now.revision != source_revision { return Err(operation_preview::STALE_SYNC.into()); }
    }
    if let Some(plan) = edit.filter(|_| !verified_zip) {
        plan.verify(&staged, tar_layout.as_ref().map(|_| path.as_path()), opts)?;
    }
    ctl.check()?;
    no_links(&path)?;
    #[cfg(windows)]
    if let Some(report)=move_report.as_deref_mut(){
        let plan=prepared.as_ref().and_then(|p|p.proof.as_ref()).ok_or("missing archive move proof")?;
        let binding=edit_source::CandidateIdentityBinding::from_pinned(crate::engine_stream::pin(output.path())?)?;
        source.check_review(opts)?;
        let guard=source.commit_tracked_guarded(output,binding,opts,|exact|archive_add::move_proof::verify_locked_candidate(exact,plan,opts))?;
        report.target_committed=true;
        archive_move::finish(plan,&guard,opts,report);
        drop(guard);
    }else{source.commit_tracked(output, opts)?;}
    #[cfg(not(windows))]
    fs::rename(&staged, &path).map_err(|e| e.to_string())?;
    #[cfg(windows)]
    if let Some(report) = move_report {
        report.summarize();
        ctl.set("complete", Some(100), &report.summary);
        return Ok(receipt);
    }
    ctl.set("complete", Some(100), "Archive updated");
    Ok(receipt)
}
pub fn update_with_control(
    path: &str,
    action: &str,
    inputs: &[String],
    opts: &EngineOptions,
    ctl: &JobControl,
) -> Result<(), String> {
    let mut o = opts.clone();
    o.control = Some(ctl.clone());
    update(path, action, inputs, &o)
}
/// Preview an independent stream with a caller-selected bound (at most 32 MiB).
/// The decoder is stopped at limit+1 bytes; unknown size never implies unlimited IO.
pub fn preview_raw_stream(path: &str, name: &str, opts: &EngineOptions, limit: u64) -> Result<Vec<u8>, String> {
    let _policy = crate::machine_policy::scope();
    if limit == 0 || limit > 32 * 1024 * 1024 { return Err("invalid raw stream preview limit".into()); }
    let format=crate::stream_formats::raw_format(path).ok_or("raw stream format required")?;
    crate::stream_formats::validate_raw_options(opts)?;
    let absolute=absolute(path)?;
    let mut source=crate::engine_stream::pin(&absolute)?;
    validate_name(name)?;
    let (entries, _)=list_raw_with_source(path,opts,&mut source)?;
    let entry=entries.iter().find(|entry| !entry.is_dir && path_key(Path::new(&entry.name))==path_key(Path::new(name)))
        .ok_or("preview entry not found")?;
    if entry.size_known && entry.size>limit { return Err("preview exceeds size limit".into()); }
    let bytes=crate::engine_stream::preview(&absolute,format,opts,limit)?;
    if entry.size_known && bytes.len() as u64!=entry.size {return Err("preview size mismatch".into());}
    Ok(bytes)
}
pub(crate) fn bounded_preview_command(
    path: &Path, format: Option<&str>, member: Option<&str>, opts: &EngineOptions, allow_zealfs: bool,
) -> Result<(PathBuf, Vec<String>), String> {
    let policy = crate::machine_policy::scope();
    let program = executable()?;
    let mut args = base("x", opts)?;
    args.retain(|value| value != "-bsp2");
    args.extend(["-so".into(), "-bso2".into(), "-bsp0".into()]);
    if let Some(format) = format { args.push(format!("-t{format}")); }
    if !allow_zealfs && has_zealfs_handler(&program) && policy.handler_may_be_enabled("ZealFS") {
        args.push("-stxZealFS".into());
    }
    if let Some(name) = member { args.push(format!("-i!{name}")); }
    args.extend(["--".into(), path.display().to_string()]);
    zip_volume_view::apply_read_hint(&mut args);
    Ok((program, args))
}

fn preview_raw(path: &str, name: &str, opts: &EngineOptions, limit: u64) -> Result<Vec<u8>, String> {
    let ctl = control(opts);
    ctl.check()?;
    if crate::stream_formats::raw_format(path).is_some() {
        return preview_raw_stream(path, name, opts, limit);
    }
    let requested = validate_name(name)?;
    let path_abs = absolute(path)?;
    let mut source = crate::engine_stream::pin(&path_abs)?;
    let listed = list_raw_with_source(path, opts, &mut source);
    #[cfg(nana_selected_worker)]
    if match &listed {
        Err(e) => zip_projection::collision_error(e),
        Ok((entries, _)) => zip_projection::file_parent(entries),
    } && direct_preview_zip(&mut source)? {
        return zip_projection::preview(&path_abs, &mut source, name, opts, limit, false).map(|p| p.0);
    }
    let (list, payload_source) = listed?;
    // Engine listings have already rejected duplicate mapped names in
    // validate_listing_member. A literal match is therefore unambiguous.
    // Preserve mapped-name lookup for aliases and other directory sources.
    let exact = if matches!(payload_source, PayloadSource::Engine) {
        list.iter().find(|entry| !entry.is_dir && entry.name == name)
    } else { None };
    let e = exact.or_else(|| list.iter().find(|entry| {
        !entry.is_dir && validate_name(&entry.name).is_ok_and(|path| path == requested)
    })).ok_or("preview entry not found")?;
    read_preview_entry(&path_abs, e, &payload_source, opts, limit, false, false).map(|(bytes, _)| bytes)
}

fn read_preview_entry(
    path: &Path, entry: &Entry, payload_source: &PayloadSource, opts: &EngineOptions,
    limit: u64, text_prefix: bool, zip_crc: bool,
) -> Result<(Vec<u8>, bool), String> {
    let policy = crate::machine_policy::scope();
    let ctl = control(opts);
    ctl.check()?;
    let truncated = entry.size_known && entry.size > limit;
    if truncated && (!text_prefix || entry.encrypted) {
        return Err(format!("preview exceeds {} MiB limit", limit / 1024 / 1024));
    }
    let format = matches!(payload_source, PayloadSource::OfficialZeal).then_some("ZealFS");
    let bytes = if let PayloadSource::VerifiedZeal(files) = payload_source {
        match files.get(&path_key(Path::new(&entry.name))) {
            Some(MemoryChunk::Owned(bytes)) => bytes[..bytes.len().min(limit as usize)].to_vec(),
            _ => return Err("missing ZealFS preview entry".into()),
        }
    } else if truncated {
        if format.is_some() {
            return Err("preview exceeds size limit".into());
        }
        crate::engine_stream::member_text_prefix(path, format, &entry.name, opts, limit)?
    } else {
        let output_limit = if entry.size_known { entry.size } else { limit };
        crate::engine_stream::bounded_member_preview(path, format, Some(&entry.name), opts, output_limit, format.is_some())?
    };
    let expected = entry.size.min(limit);
    if (entry.size_known && bytes.len() as u64 != expected) || bytes.len() as u64 > limit {
        return Err("preview size mismatch".into());
    }
    #[cfg(nana_selected_worker)]
    let crc = zip_crc || matches!(payload_source, PayloadSource::Rar { .. });
    #[cfg(not(nana_selected_worker))]
    let crc = zip_crc;
    if !truncated && crc && !entry.crc.is_empty() {
        let expected = u32::from_str_radix(&entry.crc, 16).map_err(|_| "invalid preview CRC")?;
        if crc32fast::hash(&bytes) != expected {
            return Err("preview checksum mismatch".into());
        }
    }
    ctl.check()?;
    policy.validate_output()?;
    Ok((bytes, truncated))
}

/// Cache eligibility concerns the pinned bytes, not the input suffix alone.
pub fn direct_preview_zip(source: &mut File) -> Result<bool, String> {
    source.rewind().map_err(|e| e.to_string())?;
    let mut magic = [0; 4];
    if source.read(&mut magic).map_err(|e| e.to_string())? != magic.len()
        || &magic != b"PK\x03\x04"
    {
        return Ok(false);
    }
    Ok(zip_volume_view::single_disk_record(source)?.is_some_and(|end| {
        !end.zip64 && u64::from(end.directory) + u64::from(end.directory_size) == end.end_record
    }))
}

/// Use one validated directory for several preview reads. The source, its
/// ancestors and its participating volumes stay pinned through the callback.
pub fn with_preview_batch<T>(
    path: &str, names: &[&str], opts: &EngineOptions,
    read: impl FnOnce(&mut dyn FnMut(&str, u64, bool) -> Result<(Vec<u8>, bool), String>) -> Result<T, String>,
) -> Result<Option<T>, String> {
    let policy = crate::machine_policy::scope();
    if compound_tar(path) {
        return compressed_tar::with_preview_batch(path, names, opts, read);
    }
    let path_abs = absolute(path)?;
    let extension = path_abs.extension().and_then(|s| s.to_str()).unwrap_or("");
    if !["zip", "rar", "7z", "tar"].iter().any(|ext| extension.eq_ignore_ascii_case(ext)) {
        return Ok(None);
    }
    with_archive_read_source(path, opts, false, |source_path, opts| {
        let path = absolute(source_path)?;
        let mut source = crate::engine_stream::pin(&path)?;
        // Only direct ZIP/RAR/7z/TAR use this route. A misleading suffix still goes
        // through the normal format dispatcher.
        let mut magic = [0; 8];
        let size = source.read(&mut magic).map_err(|error| error.to_string())?;
        let magic = &magic[..size];
        let zip = magic.starts_with(b"PK\x03\x04") || magic.starts_with(b"PK\x05\x06");
        let rar = magic.starts_with(b"Rar!\x1a\x07");
        let seven_zip = magic.starts_with(crate::sevenz::MAGIC)
            && zip_input_probe::signature(&mut source)? == Some("7z");
        let tar = extension.eq_ignore_ascii_case("tar") && compressed_tar::has_ustar_header(&source)?;
        if !zip && !rar && !seven_zip && !tar {
            return Ok(None);
        }
        #[cfg(not(nana_selected_worker))]
        if rar { return Ok(None); }
        #[cfg(nana_selected_worker)]
        let _rar_volumes = if rar {
            let Some((_format, pins)) = selected_worker::rar_listing::direct_volumes(&path, &mut source, &control(opts))? else {
                return Ok(None);
            };
            pins
        } else {
            Vec::new()
        };
        let typed_zip = zip && extension.eq_ignore_ascii_case("zip") && direct_preview_zip(&mut source)?;
        let perform = || {
            let listed = list_raw_with_source(source_path, opts, &mut source);
            #[cfg(nana_selected_worker)]
            if typed_zip && match &listed {
                Err(e) => zip_projection::collision_error(e),
                Ok((entries, _)) => zip_projection::file_parent(entries),
            } {
                return read(&mut |name, limit, prefix| {
                    if !names.contains(&name) { return Err("preview entry not found".into()); }
                    zip_projection::preview(&path, &mut source, name, opts, limit, prefix)
                });
            }
            let (entries, payload_source) = listed?;
            let requested: HashSet<_> = names.iter().filter_map(|name| validate_name(name).ok()).collect();
            let mut members = HashMap::new();
            // Reuse the validated path, but finish checking every entry and
            // implicit parent before the first preview read.
            inspect_tree(&entries, |entry, rel| {
                if !entry.is_dir && requested.contains(rel) {
                    members.insert(rel.to_owned(), entry);
                }
            })?;
            // Retain the complete source pin and engine-approved membership.
            // Only ordinary, direct ZIP thumbnail batches can use this reader.
            let mut tiles = if typed_zip && path == path_abs && matches!(payload_source, PayloadSource::Engine) {
                zip_tiles::Batch::prepare(&mut source, &path, &entries, names, opts)?
            } else {
                None
            };
            read(&mut |name, limit, prefix| {
                if limit == 0 || limit > 32 * 1024 * 1024 {
                    return Err("invalid archive preview limit".into());
                }
                let requested = validate_name(name)?;
                let entry = members.get(&requested).ok_or("preview entry not found")?;
                if !prefix && entry.size <= limit {
                    if let Some(batch) = tiles.as_mut() {
                        return batch.read(entry, limit).map(|bytes| (bytes, false));
                    }
                }
                read_preview_entry(&path, entry, &payload_source, opts, limit, prefix, typed_zip)
            })
        };
        let result = if typed_zip {
            zip_volume_view::with_hint(path.clone(), "-tzip".into(), perform)?
        } else {
            perform()?
        };
        policy.validate_output()?;
        Ok(Some(result))
    })
}

#[cfg(all(test, windows))]
mod bounded_preview_tests {
    use super::*;
    use std::io::Write;

    #[test]
    fn previews_exact_zip_members_and_enforces_selected_size_bound() {
        let tmp = tempfile::tempdir().unwrap();
        let file = tmp.path().join("preview.zip");
        let mut zip = zip::ZipWriter::new(File::create(&file).unwrap());
        let options = zip::write::SimpleFileOptions::default()
            .compression_method(zip::CompressionMethod::Stored);
        for (name, content) in [
            ("nested/@notes [1].txt", b"hello".as_slice()),
            ("nested/@notes 1.txt", b"another"),
            ("empty.txt", b""),
        ] {
            zip.start_file(name, options).unwrap();
            zip.write_all(content).unwrap();
        }
        zip.finish().unwrap();
        let path = file.to_str().unwrap();
        let opts = &EngineOptions::default();
        assert_eq!(preview_limited(path, "nested/@notes [1].txt", opts, 5).unwrap(), b"hello");
        assert!(preview_limited(path, "nested/@notes [1].txt", opts, 4).unwrap_err().contains("limit"));
        assert_eq!(preview_limited(path, "empty.txt", opts, 1).unwrap(), b"");
        assert!(preview_limited(path, "nested/not-present.txt", opts, 5).unwrap_err().contains("not found"));
    }

    #[test]
    fn preview_resolves_mapped_names_and_rejects_late_conflicts_before_reading() {
        let tmp = tempfile::tempdir().unwrap();
        let opts = &EngineOptions::default();
        for conflict in [false, true] {
            let path = tmp.path().join(format!("mapped-{conflict}.zip"));
            let mut zip = zip::ZipWriter::new(File::create(&path).unwrap());
            let config = zip::write::SimpleFileOptions::default()
                .compression_method(zip::CompressionMethod::Stored);
            zip.start_file("nested/pic.txt", config).unwrap();
            zip.write_all(b"pic").unwrap();
            if conflict {
                zip.start_file("nested", config).unwrap();
            }
            zip.finish().unwrap();
            let path = path.to_str().unwrap();
            let name = r"nested\.\pic.txt";
            if !conflict {
                assert_eq!(preview_limited(path, name, opts, 3).unwrap(), b"pic");
            }
            let result = with_preview_batch(path, &[name], opts, |read| {
                assert!(!conflict);
                assert_eq!(read(name, 3, false)?, (b"pic".to_vec(), false));
                Ok(())
            });
            if conflict {
                assert!(result.unwrap_err().contains("conflicting archive paths"));
            } else {
                assert!(matches!(result, Ok(Some(()))), "{result:?}");
            }
        }
    }

    #[test]
    fn shared_zip64_preview_reads_selected_members_and_holds_source() {
        let root = tempfile::tempdir().unwrap();
        let path = root.path().join("big.zip");
        let mut zip = zip::ZipWriter::new(File::create(&path).unwrap());
        let config = zip::write::SimpleFileOptions::default()
            .compression_method(zip::CompressionMethod::Stored);
        for i in 0..100_001 {
            zip.start_file(format!("items/{i}"), config).unwrap();
        }
        for (name, bytes) in [("first.txt", b"first".as_slice()), ("last.txt", b"last")] {
            zip.start_file(name, config).unwrap();
            zip.write_all(bytes).unwrap();
        }
        zip.finish().unwrap();
        let options = EngineOptions::default();
        let outcome = with_preview_batch(path.to_str().unwrap(), &["first.txt", "last.txt", "absent.txt"], &options, |read| {
            assert!(fs::OpenOptions::new().write(true).open(&path).is_err());
            assert_eq!(read("first.txt", 32, false)?, (b"first".to_vec(), false));
            assert_eq!(read("last.txt", 32, false)?, (b"last".to_vec(), false));
            assert!(read("absent.txt", 32, false).is_err());
            Ok(())
        });
        assert!(matches!(outcome, Ok(Some(()))), "{outcome:?}");
    }

    #[cfg(nana_selected_worker)]
    #[test]
    fn shared_rar_preview_reads_selected_member_under_a_live_pin() {
        let root = tempfile::tempdir().unwrap();
        let path = root.path().join("sample.rar");
        fs::write(&path, include_bytes!("../tests/fixtures/deep/rar5-m3.rar")).unwrap();
        let before = fs::read(&path).unwrap();
        let result = with_preview_batch(path.to_str().unwrap(), &["bigtext_64k.bin", "missing.bin"], &EngineOptions::default(), |read| {
            assert!(fs::OpenOptions::new().write(true).open(&path).is_err());
            let (data, clipped) = read("bigtext_64k.bin", 65_536, false)?;
            assert_eq!(data.len(), 65_536);
            assert!(!clipped);
            assert!(read("missing.bin", 128, false).is_err());
            Ok(())
        });
        assert!(matches!(result, Ok(Some(()))), "{result:?}");
        assert_eq!(fs::read(path).unwrap(), before);
    }

}

/// Header proof only. The caller still needs the complete decoded inventory.
pub fn ustar_source(file: &File) -> Result<bool, String> {
    compressed_tar::has_ustar_header(file)
}

/// Recognizes a complete, standalone 7z file by its CRC-checked start record.
pub fn standalone_7z_source(mut file: &File) -> Result<bool, String> {
    let mut header = [0u8; 32];
    let length = file.metadata().map_err(|e| e.to_string())?.len();
    if length < header.len() as u64 {
        return Ok(false);
    }
    file.seek(SeekFrom::Start(0)).and_then(|_| file.read_exact(&mut header))
        .map_err(|e| e.to_string())?;
    if !header.starts_with(b"7z\xbc\xaf\x27\x1c") || header[6] != 0 {
        return Ok(false);
    }
    let offset = u64::from_le_bytes(header[12..20].try_into().unwrap());
    let size = u64::from_le_bytes(header[20..28].try_into().unwrap());
    Ok(crc32fast::hash(&header[12..32]) == zip_u32(&header, 8)
        && offset.checked_add(size).and_then(|end| end.checked_add(32)) == Some(length))
}

pub(crate) fn compound_tar(path: &str) -> bool {
    compressed_tar::codec(path).is_some()
}
fn unpack_tar(path: &str, opts: &EngineOptions) -> Result<(tempfile::TempDir, String), String> {
    control(opts).check()?;
    let source = crate::engine_stream::pin(&absolute(path)?)?;
    let temp = tempfile::tempdir().map_err(|e| e.to_string())?;
    let inner = temp.path().join("contents.tar");
    let mut a = base("x", opts)?;
    // This route promises a declared compressed TAR container. Do not let a
    // renamed filesystem image bypass its typed listing by autodetection here.
    let format = compressed_tar::codec(path).ok_or("unsupported compressed TAR container")?;
    a.push(format!("-t{format}"));
    a.extend([
        "-so".into(),
        "--".into(),
        absolute(path)?.display().to_string(),
    ]);
    let notice = compressed_tar::fallback_notice(&source, format, temp.path());
    control(opts).set("decompressing", None, &notice);
    run(
        &a,
        None,
        opts,
        Some(File::create(&inner).map_err(|e| e.to_string())?),
    ).map_err(|error| {
        if error == "operation cancelled" { error } else { format!("{error}\n{notice}") }
    })?;
    Ok((temp, inner.display().to_string()))
}
/// Pin a validated archive and its ancestor names while preparing a desktop listing.
#[cfg(windows)]
pub fn pin_archive_for_listing(path: &Path) -> Result<impl std::ops::Deref<Target = File>, String> {
    crate::engine_stream::pin(path)
}

fn with_archive_read_source<T>(
    path: &str,
    opts: &EngineOptions,
    inherit_zone: bool,
    action: impl FnOnce(&str, &EngineOptions) -> Result<T, String>,
) -> Result<T, String> {
    #[cfg(nana_selected_worker)]
    if let Some(volume) = selected_worker::rar_listing::resolve_later_volume(path, opts)? {
        let first = volume.first.to_str().ok_or("invalid RAR source path")?;
        if inherit_zone {
            let mut options = opts.clone();
            let zone = options.zone_identifier.take()
                .unwrap_or_else(crate::motw::ZoneIdentifier::unmarked);
            options.zone_identifier = Some(volume.zone(zone)?);
            return action(first, &options);
        }
        return action(first, opts);
    }
    #[cfg(not(nana_selected_worker))]
    let _ = inherit_zone;
    with_zip_source(path, opts, |path| action(path, opts))
}

pub fn list(path: &str, opts: &EngineOptions) -> Result<Vec<Entry>, String> {
    let _policy = crate::machine_policy::scope();
    #[cfg(nana_selected_worker)]
    if let Some(volume) = selected_worker::rar_listing::resolve_later_volume(path, opts)? {
        return Ok(volume.entries);
    }
    list_as_named(path, opts)
}

fn list_as_named(path: &str, opts: &EngineOptions) -> Result<Vec<Entry>, String> {
    let read = || with_zip_source(path, opts, |path| {
        if let Some(codec) = compressed_tar::codec(path) {
            let mut entries = if let Some(result) = compressed_tar::scan(path, opts, compressed_tar::Request::List)? {
                result.entries
            } else {
                let (_temp, inner) = unpack_tar(path, opts)?;
                list_raw(&inner, opts)?
            };
            // TAR block padding is not a compressed length. The outer stream
            // shares a codec across members, including on the fallback path.
            let method = format!("TAR + {codec}");
            for entry in &mut entries {
                entry.packed_size = 0;
                if !entry.is_dir { entry.method.clone_from(&method); }
            }
            Ok(entries)
        } else {
            list_raw(path, opts)
        }
    });
    let result=read();
    #[cfg(windows)]
    if result.is_err() && edit_source::recover_missing(Path::new(path))? { return read(); }
    result
}
#[cfg(nana_selected_worker)]
pub(crate) fn salvage_zip(path: &str, dest: &str, opts: &EngineOptions) -> Result<usize, String> {
    let _policy = crate::machine_policy::native("ZIP item recovery")?;
    if opts.selected.is_empty() || opts.overwrite != "error" || opts.password.is_some()
        || opts.threads.is_some() {
        return Err("抢救仅支持未加密 ZIP 的选中项，不能覆盖已有文件".into());
    }
    let path = absolute(path)?;
    let mut source = crate::engine_stream::pin(&path)?;
    if zip_volume_view::single_disk_record(&mut source)?.is_none() {
        return Err("抢救仅支持有完整目录的单卷 ZIP".into());
    }
    let path_str = path.to_str().ok_or("无效的 ZIP 路径")?;
    let detected = crate::operations::with_name_codepage(path_str, opts);
    let codepage = detected.as_ref().unwrap_or(opts).codepage;
    let options = EngineOptions {
        selected: opts.selected.clone(), zip_salvage: true, codepage, control: opts.control.clone(),
        zone_identifier: Some(crate::motw::archive_context(&path)?), ..Default::default()
    };
    extract_raw_with_selection(path_str, dest, &options, false)
}

pub fn extract(path: &str, dest: &str, opts: &EngineOptions) -> Result<usize, String> {
    extract_with_projection(path, dest, opts, false)
}
pub(crate) fn extract_with_projection(path: &str, dest: &str, opts: &EngineOptions, allow_unencrypted_projection: bool) -> Result<usize, String> {
    let _policy = crate::machine_policy::scope();
    let mut marked;
    let opts = if opts.zone_identifier.is_none() {
        marked = opts.clone();
        marked.zone_identifier = Some(crate::motw::archive_context(Path::new(path))?);
        &marked
    } else {
        opts
    };
    with_archive_read_source(path, opts, true, |path, opts| {
        if compound_tar(path) && opts.selected.is_empty() {
            let (_temp, inner) = unpack_tar(path, opts)?;
            extract_raw_with_selection(&inner, dest, opts, allow_unencrypted_projection)
        } else {
            extract_raw_with_selection(path, dest, opts, allow_unencrypted_projection)
        }
    })
}

/// Compute the smart layout from the extraction listing while the source is pinned.
pub(crate) fn extract_smart_engine(
    path: &str,
    base: &str,
    opts: &EngineOptions,
    allow_unencrypted_projection: bool,
) -> Result<(usize, crate::smart_extract::Layout), String> {
    let mut options = opts.clone();
    if options.zone_identifier.is_none() {
        options.zone_identifier = Some(crate::motw::archive_context(Path::new(path))?);
    }
    with_archive_read_source(path, &options, true, |source, options| {
        let mut layout = None;
        let files = extract_raw_to(source, options, allow_unencrypted_projection, None, |entries| {
            let planned = crate::smart_extract::layout(path, base, entries, options)?;
            let directory = absolute(&planned.directory)?;
            layout = Some(planned);
            Ok(directory)
        })?;
        Ok((files, layout.ok_or("missing smart extraction layout")?))
    })
}

pub fn test(path: &str, opts: &EngineOptions) -> Result<(), String> {
    let _policy = crate::machine_policy::scope();
    with_archive_read_source(path, opts, false, |path, opts| {
        if !compound_tar(path) {
            return test_raw(path, opts);
        }
        if compressed_tar::scan(path, opts, compressed_tar::Request::Test)?.is_some() {
            return Ok(());
        }
        // Unpacking checks the outer decoder status and checksum. Then the
        // engine tests extensions that the streaming reader leaves to it.
        let (_temp, inner) = unpack_tar(path, opts)?;
        test_raw(&inner, opts)
    })
}
pub fn preview(path: &str, name: &str, opts: &EngineOptions) -> Result<Vec<u8>, String> {
    preview_limited(path, name, opts, 32 * 1024 * 1024)
}

pub fn preview_limited(path: &str, name: &str, opts: &EngineOptions, limit: u64) -> Result<Vec<u8>, String> {
    let policy = crate::machine_policy::scope();
    if limit == 0 || limit > 32 * 1024 * 1024 { return Err("invalid archive preview limit".into()); }
    let bytes = with_archive_read_source(path, opts, false, |path, opts| {
        if compound_tar(path) {
            let requested = validate_name(name)?;
            if let Some(result) = compressed_tar::scan(path, opts, compressed_tar::Request::Preview(&requested, limit))? {
                return result.bytes.ok_or_else(|| "preview entry not found".to_owned());
            }
            let (_temp, inner) = unpack_tar(path, opts)?;
            preview_raw(&inner, name, opts, limit)
        } else {
            preview_raw(path, name, opts, limit)
        }
    })?;
    policy.validate_output()?;
    Ok(bytes)
}
// Keep the already-open output handle for metadata, avoiding both a second
// path lookup and a path-substitution window between publication and timestamp.
fn archive_modified_time(value: &str) -> Option<std::time::SystemTime> {
    use chrono::TimeZone;
    let utc = value.strip_suffix('Z');
    let date =
        chrono::NaiveDateTime::parse_from_str(utc.unwrap_or(value), "%Y-%m-%d %H:%M:%S%.f").ok()?;
    let date = if utc.is_some() {
        date.and_utc()
    } else {
        // Keep adapters/older external engines' existing local-time semantics.
        chrono::Local
            .from_local_datetime(&date)
            .earliest()?
            .with_timezone(&chrono::Utc)
    };
    let seconds = date.timestamp();
    let nanos = Duration::from_nanos(date.timestamp_subsec_nanos() as u64);
    let whole = if seconds < 0 {
        std::time::UNIX_EPOCH.checked_sub(Duration::from_secs(seconds.unsigned_abs()))?
    } else {
        std::time::UNIX_EPOCH.checked_add(Duration::from_secs(seconds as u64))?
    };
    whole.checked_add(nanos)
}

fn restore_open_file_metadata(file: &File, entry: &Entry) -> Result<(), String> {
    if let Some(timestamp) = archive_modified_time(&entry.modified) {
        file.set_times(fs::FileTimes::new().set_modified(timestamp))
            .map_err(|e| e.to_string())?;
    }
    if entry.attributes.contains('R') {
        let mut permissions = file.metadata().map_err(|e| e.to_string())?.permissions();
        permissions.set_readonly(true);
        file.set_permissions(permissions)
            .map_err(|e| e.to_string())?;
    }
    Ok(())
}
pub(crate) fn restore_metadata(path: &Path, entry: &Entry) -> Result<(), String> {
    if let Some(timestamp) = archive_modified_time(&entry.modified) {
        let mut options = fs::OpenOptions::new();
        options.write(true);
        #[cfg(windows)]
        {
            use std::os::windows::fs::OpenOptionsExt;
            options.access_mode(0x100).custom_flags(0x02000000);
        }
        let file = options.open(path).map_err(|e| e.to_string())?;
        file.set_times(fs::FileTimes::new().set_modified(timestamp))
            .map_err(|e| e.to_string())?;
    }
    if entry.attributes.contains('R') {
        let mut permissions = fs::metadata(path).map_err(|e| e.to_string())?.permissions();
        permissions.set_readonly(true);
        fs::set_permissions(path, permissions).map_err(|e| e.to_string())?;
    }
    Ok(())
}

fn create_libarchive(
    out: &str,
    inputs: &[String],
    _format: &str,
    opts: &EngineOptions,
) -> Result<Vec<String>, String> {
    use std::io::Write;
    let ctl = control(opts);
    ctl.check()?;
    let _ = base("a", opts)?;
    let method = opts
        .method
        .as_deref()
        .map(|s| s.trim().to_ascii_lowercase());
    if method
        .as_deref()
        .is_some_and(|m| !matches!(m, "xz" | "store" | "copy"))
    {
        return Err("ZIPX method must be XZ or Store".into());
    }
    let stored = method
        .as_deref()
        .is_some_and(|m| matches!(m, "store" | "copy"))
        || (method.is_none() && opts.level == Some(0));
    let encryption = opts
        .encryption
        .as_deref()
        .map(|s| s.trim().to_ascii_lowercase());
    if encryption.is_some() && opts.password.is_none() {
        return Err("encryption requires a password".into());
    }
    let aes = match encryption.as_deref() {
        None | Some("aes256") => zip::AesMode::Aes256,
        Some("aes128") => zip::AesMode::Aes128,
        Some("aes192") => zip::AesMode::Aes192,
        Some("zipcrypto") => {
            return Err(
                "ZIPX ZipCrypto creation is not supported by the native writer; use ZIP or AES"
                    .into(),
            )
        }
        _ => return Err("unsupported ZIPX encryption method".into()),
    };

    if opts.level.is_some_and(|v| v > 9) || opts.volume_bytes == Some(0) {
        return Err("invalid compression options".into());
    }
    let paths = input_paths(inputs)?;
    let out = absolute(out)?;
    no_links(&out)?;
    if out.exists() {
        return Err("output archive already exists".into());
    }
    let parent = out.parent().ok_or("output has no parent")?;
    // Reject containment before creating any directories inside the input tree.
    let ancestor = parent
        .ancestors()
        .find(|p| p.exists())
        .ok_or("output parent has no existing ancestor")?;
    reject_output_in_inputs(ancestor, &paths)?;
    fs::create_dir_all(parent).map_err(|e| e.to_string())?;
    reject_output_in_inputs(parent, &paths)?;
    let temp = tempfile::tempdir_in(parent).map_err(|e| e.to_string())?;
    let staged = temp.path().join("archive.zipx");
    let mut files = Vec::<(PathBuf, String, bool)>::new();
    let mut names = HashSet::new();
    let mut pending = paths
        .iter()
        .map(|p| {
            (
                p.clone(),
                p.file_name().unwrap().to_string_lossy().into_owned(),
            )
        })
        .collect::<Vec<_>>();
    while let Some((p, name)) = pending.pop() {
        ctl.check()?;
        no_links(&p)?;
        validate_new_member_name(&name)?;
        if !names.insert(name.to_lowercase()) {
            return Err("archive names collide".into());
        }
        let meta = fs::metadata(&p).map_err(|e| e.to_string())?;
        if !meta.is_file() && !meta.is_dir() {
            return Err("unsupported input file type".into());
        }
        if meta.is_dir() {
            for child in fs::read_dir(&p).map_err(|e| e.to_string())? {
                let child = child.map_err(|e| e.to_string())?;
                pending.push((
                    child.path(),
                    format!("{name}/{}", child.file_name().to_string_lossy()),
                ));
            }
        }
        files.push((p, name, meta.is_dir()));
    }
    files.sort_by(|a, b| a.1.cmp(&b.1));
    let mut writer = zip::ZipWriter::new(File::create(&staged).map_err(|e| e.to_string())?);
    for (i, (p, name, is_dir)) in files.iter().enumerate() {
        ctl.check()?;
        no_links(p)?;
        ctl.set(
            "compressing",
            Some(((i * 100) / files.len().max(1)) as u8),
            "Creating ZIPX with XZ compression",
        );
        let meta = fs::metadata(p).map_err(|e| e.to_string())?;
        let mut options: zip::write::FileOptions<'_, '_, ()> = zip::write::FileOptions::default()
            .compression_method(if *is_dir || meta.len() == 0 || stored {
                zip::CompressionMethod::Stored
            } else {
                zip::CompressionMethod::Xz
            })
            .compression_level(if *is_dir || meta.len() == 0 || stored {
                None
            } else {
                opts.level.map(|v| v as i64)
            })
            .large_file(meta.len() >= u32::MAX as u64);
        if let Ok(modified) = meta.modified() {
            use chrono::{Datelike, Timelike};
            let date: chrono::DateTime<chrono::Local> = modified.into();
            if let Ok(time) = zip::DateTime::from_date_and_time(
                date.year() as u16,
                date.month() as u8,
                date.day() as u8,
                date.hour() as u8,
                date.minute() as u8,
                date.second() as u8,
            ) {
                options = options.last_modified_time(time);
            }
        }
        if *is_dir {
            writer
                .add_directory(format!("{name}/"), options)
                .map_err(|e| e.to_string())?;
            continue;
        }
        if let Some(password) = opts.password.as_deref() {
            options = options.with_aes_encryption(aes, password);
        }
        writer
            .start_file(name, options)
            .map_err(|e| e.to_string())?;
        let mut input = File::open(p).map_err(|e| e.to_string())?;
        let mut buffer = vec![0u8; 1024 * 1024];
        let mut total = 0u64;
        loop {
            ctl.check()?;
            let n = input.read(&mut buffer).map_err(|e| e.to_string())?;
            if n == 0 {
                break;
            }
            writer.write_all(&buffer[..n]).map_err(|e| e.to_string())?;
            total += n as u64;
        }
        let after = input.metadata().map_err(|e| e.to_string())?;
        if total != meta.len()
            || after.len() != meta.len()
            || after.modified().ok() != meta.modified().ok()
        {
            return Err("input changed during compression".into());
        }
    }
    writer
        .finish()
        .map_err(|e| e.to_string())?
        .sync_all()
        .map_err(|e| e.to_string())?;
    test(staged.to_str().ok_or("invalid staging path")?, opts)?;
    ctl.check()?;
    let mut outputs = Vec::new();
    if let Some(volume) = opts.volume_bytes {
        let length = fs::metadata(&staged).map_err(|e| e.to_string())?.len();
        let count = length.div_ceil(volume);
        if count > 10000 {
            return Err("too many output volumes (maximum 10000)".into());
        }
        let mut input = File::open(&staged).map_err(|e| e.to_string())?;
        let mut parts = Vec::new();
        let mut buffer = vec![0u8; 1024 * 1024];
        for i in 1..=count {
            ctl.check()?;
            let target = PathBuf::from(format!("{}.{i:03}", out.display()));
            no_links(&target)?;
            if target.exists() {
                return Err("output volume already exists".into());
            }
            let part = temp.path().join(format!("part-{i}"));
            let mut output = File::create(&part).map_err(|e| e.to_string())?;
            let mut remaining = volume;
            while remaining > 0 {
                ctl.check()?;
                let cap = buffer.len().min(remaining.min(usize::MAX as u64) as usize);
                let n = input.read(&mut buffer[..cap]).map_err(|e| e.to_string())?;
                if n == 0 {
                    break;
                }
                output.write_all(&buffer[..n]).map_err(|e| e.to_string())?;
                remaining -= n as u64;
            }
            output.sync_all().map_err(|e| e.to_string())?;
            parts.push((part, target));
        }
        compression_outputs::require_free_volume_base(&out, &ctl)?;
        outputs = compression_outputs::publish(&parts, &ctl, false)?;
    } else {
        publish_new(&staged, &out, &ctl)?;
        outputs.push(out.display().to_string());
    }
    ctl.set("complete", Some(100), "Archive created");
    Ok(outputs)
}

fn publish_new(staged: &Path, target: &Path, ctl: &JobControl) -> Result<(), String> {
    publish_new_with_time(staged,target,ctl,false)
}
fn publish_new_with_time(staged: &Path, target: &Path, ctl: &JobControl, preserve_time: bool) -> Result<(), String> {
    ctl.check()?;
    no_links(target)?;
    // Capture the finalized staged object before its public name exists.
    // Release the read pin before publication, retaining only an identity
    // reference and byte proof. Never authorize by reopening the target.
    #[cfg(windows)]
    let pending = created_output::prepare_staged(target, staged, ctl)?;
    // Same-volume hard-link publication is atomic and never replaces an existing name.
    // The private staging link is removed by TempDir, leaving only the published link.
    if fs::hard_link(staged, target).is_ok() {
        #[cfg(windows)]
        pending.commit();
        return Ok(());
    }
    if target.exists() {
        return Err(format!("output exists: {}", target.display()));
    }
    publish_new_copy(staged,target,ctl,preserve_time)
}
// Kept separate so the copy fallback can be exercised deterministically without
// changing volume settings or weakening the production hard-link attempt.
fn publish_new_copy(staged:&Path,target:&Path,ctl:&JobControl,preserve_time:bool)->Result<(),String>{
    ctl.check()?;
    no_links(target)?;
    let parent = target.parent().ok_or("output parent missing")?;
    let mut temp = tempfile::NamedTempFile::new_in(parent).map_err(|e| e.to_string())?;
    let mut source = File::open(staged).map_err(|e| e.to_string())?;
    let modified=if preserve_time {Some(source.metadata().map_err(|e|e.to_string())?.modified().map_err(|e|e.to_string())?)}else{None};
    #[cfg(windows)]
    let mut digest = ctl.creation_capture.as_ref().map(|_| sha2::Sha256::default());
    let mut buffer = vec![0; 1024 * 1024];
    loop {
        ctl.check()?;
        let n = source.read(&mut buffer).map_err(|e| e.to_string())?;
        if n == 0 {
            break;
        }
        std::io::Write::write_all(temp.as_file_mut(), &buffer[..n]).map_err(|e| e.to_string())?;
        #[cfg(windows)]
        if let Some(hash) = &mut digest { sha2::Digest::update(hash, &buffer[..n]); }
    }
    ctl.check()?;
    no_links(target)?;
    if let Some(modified)=modified {temp.as_file().set_times(fs::FileTimes::new().set_modified(modified)).map_err(|e|e.to_string())?;}
    let published = temp.persist_noclobber(target)
        .map_err(|e| e.error.to_string())?;
    #[cfg(windows)]
    if let Some(hash) = digest {
        created_output::record_digest(target, &published, sha2::Digest::finalize(hash).into(), ctl);
    }
    drop(published);
    Ok(())
}

#[cfg(test)]
mod staging_tests {
    #[test]
    fn short_saved_values_cannot_erase_engine_authentication_diagnostics() {
        let error = "stream decode/checksum failed (2): banner\nERROR: Wrong password : sample.txt";
        for value in ["a", " ", "password", "2", "sample.txt"] {
            let options = EngineOptions { password: Some(value.into()), ..Default::default() };
            let message = super::scrub(error, &options);
            assert!(crate::engine_password::password_error(&message));
            assert!(!message.contains("sample.txt"));
        }
    }

    #[cfg(windows)]
    #[test]
    fn staged_entry_attributes_are_restored_beyond_max_path() {
        use std::os::windows::{ffi::OsStrExt, fs::MetadataExt};
        let root = tempfile::tempdir().unwrap();
        let mut dir = root.path().join("客户资料");
        while dir.as_os_str().encode_wide().count() < 300 { dir.push("客户目录2026"); }
        fs::create_dir_all(&dir).unwrap();
        let file = dir.join("invoice.txt");
        fs::write(&file, b"x").unwrap();
        let entry = |name: &str, is_dir: bool, attributes: &str| Entry { name: name.into(), is_dir,
            attributes: attributes.into(), modified: "2020-01-02 03:04:05".into(), size: 1, size_known: true,
            packed_size: 1, crc: String::new(), encrypted: false, created: String::new(),
            accessed: String::new(), method: String::new(), comment: String::new() };
        let ctl = JobControl::new();
        let mut guards = CheckedDirectories::default();
        let meta = fs::symlink_metadata(&file).unwrap();
        // Plain SetFileAttributesW failed here with "path not found" (os error 3).
        normalize_staged_entry(&file, &entry("invoice.txt", false, "R"), &meta, &ctl, &mut guards, true).unwrap();
        let after = fs::symlink_metadata(&file).unwrap();
        assert_eq!(after.file_attributes() & 0x21, 0x21);
        assert!(after.permissions().readonly());
        assert_eq!(fs::read(&file).unwrap(), b"x");
        let meta = fs::symlink_metadata(&dir).unwrap();
        normalize_staged_entry(&dir, &entry("d/", true, ""), &meta, &ctl, &mut guards, true).unwrap();
        assert!(fs::symlink_metadata(&dir).unwrap().is_dir());
        let mut permissions = after.permissions();
        #[allow(clippy::permissions_set_readonly_false)]
        permissions.set_readonly(false);
        fs::set_permissions(&file, permissions).unwrap();
    }
    #[test]
    fn stage_verification_replaces_decoder_percent_and_counts_only_checked_paths() {
        let stage = tempfile::tempdir().unwrap();
        fs::write(stage.path().join("file.bin"), b"x").unwrap();
        let ctl = JobControl::new();
        let expected = |size| {
            let key = path_key(Path::new("file.bin"));
            BTreeMap::from([(key, (false, size))])
        };

        ctl.set("decoding", Some(99), "");
        let result = verify_stage_checked(stage.path(), &expected(2), &ctl, &mut CheckedDirectories::default());
        assert!(result.unwrap_err().contains("decoded tree does not match"));
        let failed = ctl.snapshot();
        assert_eq!(failed.phase, "verifying-stage");
        assert_eq!(failed.work.unwrap().items_done, 0);

        verify_stage_checked(stage.path(), &expected(1), &ctl, &mut CheckedDirectories::default()).unwrap();
        let verified = ctl.snapshot();
        assert_eq!(verified.phase, "verifying-stage");
        let work = verified.work.unwrap();
        assert_eq!((work.items_done, work.items_total), (1, 1));
    }

    #[cfg(all(windows, target_pointer_width = "64"))]
    #[test]
    fn rar_stage_uses_existing_output_ancestor_with_sufficient_space() {
        let parent = tempfile::tempdir().unwrap();
        let dest = parent.path().join("new").join("output");
        let mut guards = CheckedDirectories::default();
        let stage = new_rar_destination_stage(&dest, &[], &mut guards).unwrap().unwrap();
        assert_eq!(stage.path().parent(), Some(parent.path()));
        assert!(!dest.exists());
        assert!(stage.protected_stage());

        let entry = Entry {
            name: "x.bin".into(), size: u64::MAX, size_known: true, packed_size: 1,
            is_dir: false, crc: String::new(), encrypted: false, modified: String::new(),
            created: String::new(), accessed: String::new(), method: String::new(),
            comment: String::new(), attributes: String::new(),
        };
        assert!(new_rar_destination_stage(&dest, &[entry], &mut guards).unwrap().is_none());
    }

    use super::*;
    #[test]
    fn copy_publication_preserves_requested_time_and_never_replaces() {
        let root=tempfile::tempdir().unwrap();let source=root.path().join("source");
        fs::write(&source,b"timestamp fixture").unwrap();
        let fixed=std::time::UNIX_EPOCH+Duration::from_secs(1_577_836_800);
        File::options().write(true).open(&source).unwrap().set_times(fs::FileTimes::new().set_modified(fixed)).unwrap();
        let target=root.path().join("target");let ctl=control(&EngineOptions::default());
        publish_new_copy(&source,&target,&ctl,true).unwrap();
        assert_eq!(fs::read(&target).unwrap(),b"timestamp fixture");
        assert_eq!(fs::metadata(&target).unwrap().modified().unwrap(),fixed);
        fs::write(&target,b"competitor").unwrap();
        assert!(publish_new_copy(&source,&target,&ctl,true).is_err());
        assert_eq!(fs::read(&target).unwrap(),b"competitor");
        assert_eq!(fs::read(&source).unwrap(),b"timestamp fixture");
    }
    #[test]
    fn canonical_empty_zip_keeps_options_selection_and_destination_checks() {
        let temp=tempfile::tempdir().unwrap();let archive=temp.path().join("empty.zip");
        let mut bytes=vec![0u8;22];bytes[..4].copy_from_slice(b"PK\x05\x06");fs::write(&archive,&bytes).unwrap();
        let path=archive.to_str().unwrap();let opts=EngineOptions::default();
        let mut pinned=crate::engine_stream::pin(&archive).unwrap();
        let (entries,payload)=list_raw_with_source(path,&opts,&mut pinned).unwrap();
        assert!(entries.is_empty());assert!(matches!(payload,PayloadSource::VerifiedEmptyZip));
        drop(pinned);
        let output=temp.path().join("out");assert_eq!(extract(path,output.to_str().unwrap(),&opts).unwrap(),0);
        assert!(output.is_dir());assert_eq!(fs::read_dir(&output).unwrap().count(),0);
        test(path,&opts).unwrap();
        for invalid in [EngineOptions{threads:Some(0),..Default::default()},EngineOptions{overwrite:"invalid".into(),..Default::default()}] {
            assert!(list(path,&invalid).is_err());assert!(extract(path,output.to_str().unwrap(),&invalid).is_err());assert!(test(path,&invalid).is_err());
        }
        let selected=EngineOptions{selected:vec!["missing.txt".into()],..Default::default()};
        let absent=temp.path().join("selected");assert!(extract(path,absent.to_str().unwrap(),&selected).is_err());assert!(!absent.exists());
        let occupied=temp.path().join("occupied");fs::write(&occupied,b"keep").unwrap();
        assert!(extract(path,occupied.to_str().unwrap(),&opts).is_err());assert_eq!(fs::read(&occupied).unwrap(),b"keep");
        assert_eq!(fs::read(&archive).unwrap(),bytes);
    }
    #[test]
    fn parallel_publication_counts_only_written_files_and_preserves_skipped_contents() {
        let (_temp, archive, _entries) = memory_zip_fixture();
        for policy in ["skip", "overwrite"] {
            let output = tempfile::tempdir().unwrap();
            let dir = output.path().join("folder");
            fs::create_dir(&dir).unwrap();
            let first = dir.join("file-000.txt");
            let last = dir.join("file-159.txt");
            fs::write(&first, b"existing").unwrap();
            fs::write(&last, b"existing").unwrap();
            let count = extract(archive.to_str().unwrap(), output.path().to_str().unwrap(),
                &EngineOptions { overwrite: policy.to_owned(), ..Default::default() }).unwrap();
            if policy == "skip" {
                assert_eq!(count, 158);
                assert_eq!(fs::read(first).unwrap(), b"existing");
                assert_eq!(fs::read(last).unwrap(), b"existing");
            } else {
                assert_eq!(count, 160);
                assert!(fs::read(first).unwrap().is_empty());
                assert_eq!(fs::read(last).unwrap(), vec![159; 3073]);
            }
        }
    }
    #[test]
    fn indexed_update_sources_and_destinations_keep_their_original_matching_rules() {
        let check = |inputs: &[&str], rename| {
            let archive = ["a-obstacle", "dir!unrelated", "dir\\item", "plain.txt", "CASE", "sub/explicit/"];
            validate_update_names(archive.map(str::to_owned).to_vec(),
                &inputs.iter().map(|s| s.to_string()).collect::<Vec<_>>(), rename)
        };
        assert!(check(&["plain.txt", "dir", "sub/explicit/", "dir///", "dir/item"], false).is_ok());
        assert!(check(&["plain.txt/", "missing"], false).unwrap_err().ends_with("plain.txt/"));
        assert!(check(&["DIR"], false).is_err());
        assert!(check(&["dir", "fresh", "plain.txt", "case"], true).unwrap_err().ends_with("case"));
        assert!(check(&["dir", "fresh", "missing", "CASE"], true).unwrap_err().ends_with("missing"));
        assert!(check(&["plain.txt", "dir"], true).is_ok());
        assert!(check(&["plain.txt", "Plain.TXT"], true).is_ok());
        assert!(check(&["plain.txt", "plain.txt"], true).is_err());
        let ambiguous = ["plain.txt", "PLAIN.txt"].map(str::to_owned).to_vec();
        assert!(validate_update_names(ambiguous, &["plain.txt".into(), "Plain.txt".into()], true).is_err());
    }
    #[test]
    fn large_listing_preserves_record_boundaries_and_global_validation() {
        use std::io::Write;
        let first = "Path = a\nComment = ";
        for boundary in [131071, 131072, 131073] {
            let mut text = first.to_owned();
            text.push_str(&"x".repeat(boundary - first.len()));
            text.push_str("\r\n\r\nPath = 中文\nSize = 1");
            let mut log = tempfile::tempfile().unwrap();
            log.write_all(text.as_bytes()).unwrap();
            log.rewind().unwrap();
            let actual = large_directory(&mut log, &JobControl::new()).unwrap().unwrap();
            let expected = parse_listing(text.as_bytes()).unwrap();
            assert_eq!(serde_json::to_value(actual).unwrap(), serde_json::to_value(expected).unwrap());
            log.seek(SeekFrom::End(0)).unwrap();
            log.write_all(b"\n\nPath = A\nSize = 1").unwrap();
            log.rewind().unwrap();
            assert!(large_directory(&mut log, &JobControl::new()).unwrap().is_none());
            assert_eq!(log.stream_position().unwrap(), 0);
            assert!(parse_listing(&read_engine_output(log).unwrap()).unwrap_err().contains("duplicate"));
        }
    }
    #[test]
    fn technical_listing_preserves_mixed_line_endings_and_metadata() {
        let data = b"Path = a\r\nSize = 2\nPacked Size = 1\r\nCRC = ff\n\t\nEncrypted = +\r\nModified = date\nMethod = M\nComment = kept \r\nAttributes = A\r\n\nPath = b/\nFolder = +";
        let entries = parse_listing(data).unwrap();
        assert_eq!(entries.len(), 2);
        let a = &entries[0];
        assert_eq!((&*a.name, a.size, a.size_known, a.packed_size, a.is_dir), ("a", 2, true, 1, false));
        assert_eq!((&*a.crc, a.encrypted, &*a.modified, &*a.method, &*a.comment, &*a.attributes),
                   ("ff", true, "date", "M", "kept ", "A"));
        assert!(entries[1].is_dir && entries[1].size_known && entries[1].crc.is_empty());
        let controls = parse_listing(b"Path = a\r\nComment = inner\r\r\nCRC = c\r\n\r\nPath = b\nComment = end\r\r\n\r\n").unwrap();
        assert_eq!((&*controls[0].comment, &*controls[1].comment), ("inner", "end\r"));
    }

    #[test]
    fn technical_listing_created_accessed_and_legacy_payload() {
        let entries = parse_listing(b"Path = file.txt\nSize = 3\nCreated = 2025-01-02 03:04:05.1234567Z\nAccessed = 2026-02-03 04:05:06Z\n\nPath = unknown\nSize = 0\n").unwrap();
        assert_eq!((&*entries[0].created, &*entries[0].accessed),
            ("2025-01-02 03:04:05.1234567Z", "2026-02-03 04:05:06Z"));
        assert!(entries[1].created.is_empty() && entries[1].accessed.is_empty());
        let mut payload = serde_json::to_value(&entries[0]).unwrap();
        let roundtrip: Entry = serde_json::from_value(payload.clone()).unwrap();
        assert_eq!(entries[0], roundtrip);
        for field in ["created", "accessed"] {
            let mut changed = entries[0].clone();
            if field == "created" { changed.created.clear(); } else { changed.accessed.clear(); }
            assert_ne!(entries[0], changed);
            payload.as_object_mut().unwrap().remove(field);
        }
        let legacy: Entry = serde_json::from_value(payload).unwrap();
        assert!(legacy.created.is_empty() && legacy.accessed.is_empty());
        for field in ["Created", "Accessed"] {
            let duplicate = format!("Path = file.txt\n{field} = first\n{field} = second\n");
            assert_eq!(parse_listing(duplicate.as_bytes()).unwrap_err(), "ambiguous archive entry metadata");
        }
    }

    #[test]
    fn technical_listing_rejects_ambiguous_and_unsafe_records() {
        for data in [
            b"Unknown = 1\r\nUnknown = 2".as_slice(),
            b"Path = a\r\n \nPath = b",
            b"Path = a\r\ninvalid continuation",
            b"Path = a\nHard Link = target",
            b"Path = a\nAlternate Stream = +",
            b"Path = a\nSymbolic Link = target",
            b"Path = ../outside",
            b"Path = a\n\r\nPath = A",
            b"Path = a\nSize = -1",
            b"Path = a\xff",
        ] {
            assert!(parse_listing(data).is_err(), "{data:?}");
        }
    }
    #[cfg(windows)]
    #[test]
    fn abandoned_selected_publication_removes_only_its_own_empty_directories() {
        let temp = tempfile::tempdir().unwrap();
        let dest = temp.path().join("new");
        let abandoned = dest.join("empty");
        let occupied = dest.join("occupied");
        let replacement = dest.join("replacement");
        let mut guards = CheckedDirectories::default();
        guards.selected_output_root = Some(dest.clone());
        for dir in [&abandoned, &occupied, &replacement] {
            guards.create_dirs(dir).unwrap();
        }
        fs::write(occupied.join("external"), b"keep").unwrap();
        guards.held.clear();
        fs::rename(&replacement, dest.join("moved")).unwrap();
        fs::create_dir(&replacement).unwrap();
        drop(guards);
        assert!(!abandoned.exists());
        assert!(replacement.is_dir() && dest.join("moved").is_dir());
        assert_eq!(fs::read(occupied.join("external")).unwrap(), b"keep");

        let empty = temp.path().join("new-empty");
        let mut guards = CheckedDirectories::default();
        guards.selected_output_root = Some(empty.clone());
        guards.create_dirs(&empty.join("child")).unwrap();
        drop(guards);
        assert!(!empty.exists());

        let existing = temp.path().join("existing");
        fs::create_dir(&existing).unwrap();
        fs::write(existing.join("keep"), b"user-owned").unwrap();
        let mut guards = CheckedDirectories::default();
        guards.selected_output_root = Some(existing.clone());
        guards.create_dirs(&existing.join("new/nested")).unwrap();
        drop(guards);
        assert!(!existing.join("new").exists());
        assert_eq!(fs::read(existing.join("keep")).unwrap(), b"user-owned");
    }

    #[test]
    fn fallback_seven_zip_never_receives_unknown_zealfs_exclusion() {
        let root = Path::new(env!("CARGO_MANIFEST_DIR"));
        let seven = root.join("../runtime/7zip/7z.exe");
        let archive = root.join("tests/fixtures/original-bandizip/created.zipx");
        assert!(!has_zealfs_handler(&seven));
        assert!(has_zealfs_handler(Path::new("NanaZip.Universal.Console.exe")));
        let args = vec!["l".into(), "-slt".into(), "-ba".into(), "-sccUTF-8".into(),
            "--".into(), archive.display().to_string()];
        let listing = run_program(seven, &args, None, &EngineOptions::default(), None, false).unwrap();
        assert!(parse_listing(&listing).unwrap().iter().any(|entry| entry.name.ends_with("hello.txt")));
    }

    #[test]
    fn file_publication_reservation_keeps_full_copy_fallback_room() {
        let mut entries = parse_listing(b"Path = file\nSize = 123\n\n").unwrap();
        assert_eq!(file_stage_reservation(&entries), Some(246 + 64 * 1024 * 1024 + 4096));
        entries[0].size_known = false;
        assert_eq!(file_stage_reservation(&entries), None);
        entries[0].size_known = true; entries[0].size = u64::MAX;
        assert_eq!(file_stage_reservation(&entries), None);
    }

    #[cfg(all(windows, target_pointer_width = "64"))]
    #[test]
    fn file_publication_engine_route_moves_verified_identity_and_honors_cancel() {
        use std::os::windows::fs::{MetadataExt, OpenOptionsExt};
        for cancel in [false, true] {
            let temp = tempfile::tempdir().unwrap();
            let archive = temp.path().join("archive.7z");
            fs::write(&archive, b"7z\xbc\xaf'\x1c").unwrap();
            let zone_bytes = b"[ZoneTransfer]\r\nZoneId=3\r\n";
            fs::write(format!("{}:Zone.Identifier", archive.display()), zone_bytes).unwrap();
            let dest = temp.path().join("existing"); fs::create_dir(&dest).unwrap();
            let policy_handle = fs::OpenOptions::new().access_mode(0x60081).share_mode(3)
                .custom_flags(0x02200000).open(&dest).unwrap();
            crate::private_stage::ordinary_file_publication_test_parent(&policy_handle);
            drop(policy_handle);
            fs::write(dest.join("keep"), b"old unrelated file").unwrap();
            let entries = parse_listing(b"Path = nested/file.txt\nSize = 3\nModified = 2023-11-14 22:13:20.1234567Z\nAttributes = R\n\n").unwrap();
            let mut output_guards = CheckedDirectories::default(); output_guards.check(&dest).unwrap();
            let stage = new_file_publication_stage(archive.to_str().unwrap(), &dest, true, &entries, &mut output_guards)
                .unwrap().expect("ordinary NTFS existing destination qualifies");
            assert_eq!(stage.path().parent(), dest.parent());
            let mut stage_guards = stage.guards(None).unwrap();
            let source = stage.path().join("nested/file.txt");
            stage_guards.create_dirs(source.parent().unwrap()).unwrap();
            fs::write(&source, b"abc").unwrap();
            let ctl = JobControl::new();
            let zone = crate::motw::archive_context(&archive).unwrap();
            verify_stage_with_metadata(stage.path(), &expected_tree(&entries).unwrap(), &ctl,
                &mut stage_guards, Some(&entries), Some(&zone)).unwrap();
            let source_pin = File::open(&source).unwrap();
            let before = directory_identity(&source_pin).unwrap();
            let source_meta = crate::private_stage::checked_metadata(&source_pin).unwrap();
            assert_eq!(source_meta.len(), entries[0].size);
            assert_eq!(source_meta.file_attributes(), 0x21);
            assert_eq!(source_meta.modified().unwrap(), archive_modified_time(&entries[0].modified).unwrap());
            drop(source_pin);
            assert!(stage_guards.private_metadata_parent(source.parent().unwrap()).is_some(), "verified source parent must retain its strong private pin");
            let target = dest.join("nested/file.txt");
            output_guards.create_dirs(target.parent().unwrap()).unwrap();
            let target_parent = fs::OpenOptions::new().access_mode(0x200a0).share_mode(3)
                .custom_flags(0x02200000).open(target.parent().unwrap()).unwrap();
            let target_attrs = directory_attributes(&target_parent).unwrap();
            let target_auto_acl = crate::private_stage::supports_inheritance(&target_parent).unwrap();
            assert!(crate::private_stage::supports_file_publication(&target_parent).unwrap(), "target storage attributes: {target_attrs:#x}");
            assert!(target_auto_acl, "fixture must have an ordinary automatic-inheritance target DACL; attrs={target_attrs:#x}");
            assert_eq!(directory_identity(&target_parent).unwrap().0, before.0, "fixture must be on one volume");
            drop(target_parent);
            if cancel { ctl.cancel(); }
            let result = try_publish_staged_file(StagedContents::Disk(stage.path()), Path::new("nested/file.txt"),
                &entries[0], &target, false, &ctl, &mut stage_guards, &mut output_guards,None);
            if cancel {
                assert!(matches!(result, Err(message) if message == "operation cancelled"));
                assert!(source.exists()); assert!(!target.exists());
            } else {
                assert!(result.unwrap(), "qualified move returned Unavailable: target_attrs={target_attrs:#x}, target_auto_acl={target_auto_acl}, source_attrs={:#x}, source_mtime={:?}, source_size={}, source_exists={}, target_exists={}", source_meta.file_attributes(), source_meta.modified(), source_meta.len(), source.exists(), target.exists());
                assert!(!source.exists());
                assert_eq!(directory_identity(&File::open(&target).unwrap()).unwrap(), before);
                assert_eq!(fs::read(&target).unwrap(), b"abc");
                assert_eq!(fs::read(format!("{}:Zone.Identifier", target.display())).unwrap(), zone_bytes);
                assert_eq!(fs::metadata(&target).unwrap().modified().unwrap(), archive_modified_time(&entries[0].modified).unwrap());
                assert!(fs::metadata(&target).unwrap().permissions().readonly());
            }
            assert_eq!(fs::read(&archive).unwrap(), b"7z\xbc\xaf'\x1c");
            assert_eq!(fs::read(dest.join("keep")).unwrap(), b"old unrelated file");
            let remaining = if cancel { &source } else { &target };
            let attributes = fs::OpenOptions::new().access_mode(0x100).share_mode(7).open(remaining).unwrap();
            let mut permissions = attributes.metadata().unwrap().permissions(); permissions.set_readonly(false);
            attributes.set_permissions(permissions).unwrap(); drop(attributes);
            drop(stage_guards); drop(output_guards); drop(stage);
        }
    }

    #[cfg(windows)]
    #[test]
    fn file_publication_existing_extraction_keeps_conflicts_source_and_motw() {
        use std::os::windows::fs::OpenOptionsExt;
        let temp = tempfile::tempdir().unwrap();
        let input = temp.path().join("bundle"); fs::create_dir(&input).unwrap();
        fs::write(input.join("a.txt"), b"new alpha").unwrap();
        fs::write(input.join("b.txt"), b"new beta").unwrap();
        let modified = std::time::UNIX_EPOCH + Duration::new(1_700_000_000, 123_456_700);
        for path in [input.join("a.txt"), input.join("b.txt")] {
            fs::OpenOptions::new().access_mode(0x100).open(path).unwrap()
                .set_times(fs::FileTimes::new().set_modified(modified)).unwrap();
        }
        for format in ["zip", "7z"] {
            let archive = temp.path().join(format!("bundle.{format}"));
            let mut opts = EngineOptions { password: Some("file-publication-fixture".into()), level: Some(0), ..Default::default() };
            create(archive.to_str().unwrap(), &[input.display().to_string()], format, &opts).unwrap();
            let archive_bytes = fs::read(&archive).unwrap();
            let zone = b"[ZoneTransfer]\r\nZoneId=3\r\n";
            fs::write(format!("{}:Zone.Identifier", archive.display()), zone).unwrap();
            for policy in ["error", "skip", "rename", "overwrite"] {
                let dest = temp.path().join(format!("{format}-{policy}")); fs::create_dir_all(dest.join("bundle")).unwrap();
                fs::write(dest.join("bundle/a.txt"), b"old alpha sentinel").unwrap();
                fs::write(dest.join("keep"), b"unrelated sentinel").unwrap();
                opts.overwrite = policy.into();
                let result = extract(archive.to_str().unwrap(), dest.to_str().unwrap(), &opts);
                if policy == "error" {
                    assert!(result.is_err()); assert!(!dest.join("bundle/b.txt").exists());
                } else {
                    assert_eq!(result.unwrap(), if policy == "skip" { 1 } else { 2 });
                    assert_eq!(fs::read(dest.join("bundle/b.txt")).unwrap(), b"new beta");
                    assert_eq!(fs::metadata(dest.join("bundle/b.txt")).unwrap().modified().unwrap(), modified);
                    assert_eq!(fs::read(format!("{}:Zone.Identifier", dest.join("bundle/b.txt").display())).unwrap(), zone);
                }
                let a = dest.join(if policy == "rename" { "bundle/a (1).txt" } else { "bundle/a.txt" });
                if policy == "overwrite" || policy == "rename" {
                    assert_eq!(fs::read(a).unwrap(), b"new alpha");
                }
                if policy != "overwrite" { assert_eq!(fs::read(dest.join("bundle/a.txt")).unwrap(), b"old alpha sentinel"); }
                assert_eq!(fs::read(dest.join("keep")).unwrap(), b"unrelated sentinel");
                assert_eq!(fs::read(&archive).unwrap(), archive_bytes);
            }
        }
    }

    #[test]
    fn utc_metadata_parser_preserves_100ns_and_legacy_local_dates() {
        use chrono::TimeZone;
        assert_eq!(
            archive_modified_time("1970-01-01 00:00:00.1234567Z"),
            Some(std::time::UNIX_EPOCH + Duration::from_nanos(123_456_700))
        );
        assert_eq!(
            archive_modified_time("1969-12-31 23:59:59.9999999Z"),
            Some(std::time::UNIX_EPOCH - Duration::from_nanos(100))
        );
        // Distinct instants in a DST fold stay distinct; UTC has no ambiguity.
        let before = archive_modified_time("2024-11-03 05:30:00.1234567Z").unwrap();
        let after = archive_modified_time("2024-11-03 06:30:00.1234567Z").unwrap();
        assert_eq!(
            after.duration_since(before).unwrap(),
            Duration::from_secs(3600)
        );
        for value in [
            "2024-03-10 02:30:00.1234567",
            "2024-11-03 01:30:00.7654321",
            "2024-01-01 10:20:30",
            "2024-07-01 10:20:30.001",
        ] {
            let date =
                chrono::NaiveDateTime::parse_from_str(value, "%Y-%m-%d %H:%M:%S%.f").unwrap();
            let old = chrono::Local
                .from_local_datetime(&date)
                .earliest()
                .map(std::time::SystemTime::from);
            assert_eq!(
                archive_modified_time(value),
                old,
                "legacy local semantics: {value}"
            );
        }
        for value in [
            "",
            "invalid",
            "2024-02-30 00:00:00Z",
            "2024-01-01 00:00:00ZZ",
        ] {
            assert!(archive_modified_time(value).is_none(), "{value}");
        }
    }

    #[test]
    fn utc_listing_fallback_is_only_for_explicit_unknown_switch() {
        for detail in ["Unknown switch:\nslmu", "Unsupported switch:\r\n-slmu"] {
            assert!(unsupported_utc_listing_switch(&format!(
                "archive engine failed (7): banner\nCommand Line Error:\n{detail}\n"
            )));
        }
        for error in [
            "archive engine failed (2): Command Line Error:\nUnknown switch:\nslmu",
            "archive engine failed (7): Wrong password",
            "operation cancelled",
            "archive engine failed (7): Command Line Error:\nUnknown switch:\nmcp",
            "archive engine failed (7): Command Line Error:\nUnknown switch:\nslmu\nData error",
            "archive engine failed (7): slmu is unsupported",
        ] {
            assert!(!unsupported_utc_listing_switch(error), "{error}");
        }
    }

    #[cfg(windows)]
    #[test]
    fn utc_metadata_normalize_keeps_exact_timestamp_but_repairs_attributes() {
        use std::os::windows::fs::MetadataExt;
        let temp = tempfile::tempdir().unwrap();
        let path = temp.path().join("file");
        fs::write(&path, b"data").unwrap();
        let mut entry = parse_listing(
            b"Path = file\nSize = 4\nModified = 1970-01-01 00:00:00.1234567Z\nAttributes = R\n\n",
        )
        .unwrap()
        .remove(0);
        let expected = std::time::UNIX_EPOCH + Duration::from_nanos(123_456_700);
        fs::OpenOptions::new()
            .write(true)
            .open(&path)
            .unwrap()
            .set_times(fs::FileTimes::new().set_modified(expected))
            .unwrap();
        let mut guards = CheckedDirectories::owned_root(temp.path());
        normalize_staged_entry(
            &path,
            &entry,
            &fs::metadata(&path).unwrap(),
            &JobControl::default(),
            &mut guards,
            false,
        )
        .unwrap();
        assert_eq!(fs::metadata(&path).unwrap().file_attributes(), 0x21);
        assert_eq!(fs::metadata(&path).unwrap().modified().unwrap(), expected);
        entry.attributes = "A".into();
        normalize_staged_entry(
            &path,
            &entry,
            &fs::metadata(&path).unwrap(),
            &JobControl::default(),
            &mut guards,
            false,
        )
        .unwrap();
        assert_eq!(fs::metadata(&path).unwrap().file_attributes(), 0x20);
        assert_eq!(fs::metadata(&path).unwrap().modified().unwrap(), expected);
    }

    #[cfg(windows)]
    #[test]
    fn utc_metadata_roundtrips_native_staged_partial_existing_and_motw() {
        use std::os::windows::fs::OpenOptionsExt;
        let temp = tempfile::tempdir().unwrap();
        let source = temp.path().join("bundle");
        fs::create_dir(&source).unwrap();
        fs::write(source.join("a.txt"), b"alpha").unwrap();
        fs::write(source.join("b.txt"), b"beta").unwrap();
        let timestamp = std::time::UNIX_EPOCH + Duration::new(1_700_000_000, 123_456_700);
        for path in [&source, &source.join("a.txt"), &source.join("b.txt")] {
            fs::OpenOptions::new()
                .access_mode(0x100)
                .custom_flags(0x02000000)
                .open(path)
                .unwrap()
                .set_times(fs::FileTimes::new().set_modified(timestamp))
                .unwrap();
        }
        let readonly = source.join("a.txt");
        let mut permissions = fs::metadata(&readonly).unwrap().permissions();
        permissions.set_readonly(true);
        fs::set_permissions(&readonly, permissions).unwrap();
        let zone = b"[ZoneTransfer]\r\nZoneId=3\r\n";
        for format in ["zip", "7z"] {
            for encrypted in [false, true] {
                let archive = temp.path().join(format!("{format}-{encrypted}.{format}"));
                let options = EngineOptions {
                    level: Some(0),
                    solid: (format == "7z").then_some(false),
                    password: encrypted.then(|| "metadata-test-password".into()),
                    ..Default::default()
                };
                create(
                    archive.to_str().unwrap(),
                    &[source.display().to_string()],
                    format,
                    &options,
                )
                .unwrap();
                let listing = list_raw(archive.to_str().unwrap(), &options).unwrap();
                assert_eq!(listing.len(), 3);
                for entry in &listing {
                    assert!(entry.modified.ends_with('Z'), "UTC listing expected");
                    assert_eq!(archive_modified_time(&entry.modified), Some(timestamp));
                }
                for mode in ["new", "existing", "selected", "marked"] {
                    let target = temp.path().join(format!("out-{format}-{encrypted}-{mode}"));
                    if mode == "existing" {
                        fs::create_dir(&target).unwrap();
                        fs::write(target.join("keep"), b"sentinel").unwrap();
                    }
                    if mode == "marked" {
                        fs::write(format!("{}:Zone.Identifier", archive.display()), zone).unwrap();
                    }
                    let mut extract_options = options.clone();
                    if mode == "selected" {
                        extract_options.selected = vec!["bundle/a.txt".into()];
                    }
                    extract(
                        archive.to_str().unwrap(),
                        target.to_str().unwrap(),
                        &extract_options,
                    )
                    .unwrap();
                    let out = target.join("bundle/a.txt");
                    assert_eq!(fs::read(&out).unwrap(), b"alpha");
                    assert_eq!(
                        fs::metadata(&out).unwrap().modified().unwrap(),
                        timestamp,
                        "{format} encrypted={encrypted} mode={mode}"
                    );
                    assert!(fs::metadata(&out).unwrap().permissions().readonly());
                    if mode != "selected" {
                        assert_eq!(fs::read(target.join("bundle/b.txt")).unwrap(), b"beta");
                        assert_eq!(
                            fs::metadata(target.join("bundle/b.txt"))
                                .unwrap()
                                .modified()
                                .unwrap(),
                            timestamp
                        );
                        assert_eq!(
                            fs::metadata(target.join("bundle"))
                                .unwrap()
                                .modified()
                                .unwrap(),
                            timestamp
                        );
                    } else {
                        assert!(!target.join("bundle/b.txt").exists());
                    }
                    if mode == "existing" {
                        assert_eq!(fs::read(target.join("keep")).unwrap(), b"sentinel");
                    }
                    if mode == "marked" {
                        assert_eq!(
                            fs::read(format!("{}:Zone.Identifier", out.display())).unwrap(),
                            zone
                        );
                    }
                    let mut permissions = fs::metadata(&out).unwrap().permissions();
                    permissions.set_readonly(false);
                    fs::set_permissions(&out, permissions).unwrap();
                }
            }
        }
        let mut permissions = fs::metadata(&readonly).unwrap().permissions();
        permissions.set_readonly(false);
        fs::set_permissions(&readonly, permissions).unwrap();
    }

    #[cfg(windows)]
    #[test]
    fn private_fallback_stage_rejects_preoccupied_hardlinks_and_cleans_on_cancel() {
        use std::io::Write;
        let temp = tempfile::tempdir().unwrap();
        let shared = temp.path().join("shared-temp");
        fs::create_dir(&shared).unwrap();
        let icacls = PathBuf::from(std::env::var_os("SystemRoot").unwrap()).join("System32/icacls.exe");
        let result = std::process::Command::new(icacls).arg(&shared)
            .args(["/inheritance:r", "/grant:r", "*S-1-1-0:(OI)(CI)F"])
            .output().unwrap();
        assert!(result.status.success(), "{}", String::from_utf8_lossy(&result.stderr));
        assert!(!private_stage_acl(&shared).unwrap());
        let sentinel = temp.path().join("sentinel.txt");
        fs::write(&sentinel, b"untouched external data").unwrap();
        let mut output_guards = CheckedDirectories::default();
        let stage = new_fallback_stage(&shared, &mut output_guards).unwrap();
        let stage_path = stage.path().to_owned();
        assert!(private_stage_acl_handle(stage.private_root().unwrap()).unwrap());
        let mut guards = stage.guards(None).unwrap();
        assert!(guards.private_metadata_parent(stage.path()).is_some());
        assert!(fs::rename(stage.path(), shared.join("stolen")).is_err());

        // The new root's continuous pin already prevents hard-link insertion.
        assert!(fs::hard_link(&sentinel, stage.path().join("occupied.txt")).is_err());
        // Also exercise the output helper with a preoccupied legacy-style
        // directory: create_new must fail without touching the external file.
        let occupied = tempfile::tempdir().unwrap();
        let target = occupied.path().join("occupied.txt");
        fs::hard_link(&sentinel, &target).unwrap();
        let mut occupied_guards = CheckedDirectories::owned_root(occupied.path());
        assert!(create_staged_output(&target, &mut occupied_guards).is_err());
        let expected = BTreeMap::from([("occupied.txt".into(), (false, 23))]);
        let error = verify_stage_checked(occupied.path(), &expected, &JobControl::default(), &mut occupied_guards).unwrap_err();
        assert!(error.contains("hard linked"), "{error}");
        assert_eq!(fs::read(&sentinel).unwrap(), b"untouched external data");
        drop(occupied_guards);
        drop(occupied);

        let file = stage.path().join("nested/a.txt");
        create_staged_output(&file, &mut guards).unwrap().write_all(b"data").unwrap();
        let mut permissions = fs::metadata(&file).unwrap().permissions();
        permissions.set_readonly(true);
        fs::set_permissions(&file, permissions).unwrap();
        let ctl = JobControl::default();
        ctl.cancel();
        assert!(verify_stage_checked(stage.path(), &BTreeMap::new(), &ctl, &mut guards).is_err());
        drop(guards);
        drop(stage);
        assert!(!stage_path.exists(), "cancelled fallback stage must be removed");
        assert_eq!(fs::read(&sentinel).unwrap(), b"untouched external data");
        drop(output_guards);
    }

    #[cfg(windows)]
    #[test]
    fn hardlinked_stage_is_rejected_before_zone_or_attribute_changes() {
        let temp = tempfile::tempdir().unwrap();
        let stage = tempfile::tempdir().unwrap();
        let sentinel = temp.path().join("sentinel.txt");
        fs::write(&sentinel, b"sentinel").unwrap();
        fs::hard_link(&sentinel, stage.path().join("a.txt")).unwrap();
        let source = temp.path().join("source.zip");
        fs::write(&source, b"source").unwrap();
        fs::write(format!("{}:Zone.Identifier", source.display()), b"[ZoneTransfer]\r\nZoneId=3\r\n").unwrap();
        let zone = crate::motw::archive_context(&source).unwrap();
        let mut entry = Entry { created: String::new(), accessed: String::new(), name: "a.txt".into(), size: 8, size_known: true, packed_size: 0,
            is_dir: false, crc: String::new(), encrypted: false, modified: String::new(),
            method: String::new(), comment: String::new(), attributes: "R".into() };
        entry.modified = "2019-01-02 03:04:05".into();
        let before = fs::metadata(&sentinel).unwrap();
        let expected = expected_tree(std::slice::from_ref(&entry)).unwrap();
        let error = verify_stage_with_metadata(stage.path(), &expected, &JobControl::default(),
            &mut CheckedDirectories::default(), Some(&[entry]), Some(&zone)).unwrap_err();
        assert!(error.contains("hard linked"), "{error}");
        let after = fs::metadata(&sentinel).unwrap();
        assert_eq!(fs::read(&sentinel).unwrap(), b"sentinel");
        assert_eq!(before.modified().unwrap(), after.modified().unwrap());
        assert_eq!(before.permissions().readonly(), after.permissions().readonly());
        assert!(!PathBuf::from(format!("{}:Zone.Identifier", sentinel.display())).exists());
    }

    #[test]
    fn bounded_sevenz_memory_is_shared_and_verifies_unselected_corruption() {
        let temp = tempfile::tempdir().unwrap();
        let path = temp.path().join("fixture.7z");
        fs::write(
            &path,
            crate::sevenz::memory_test_fixture(true, false, false),
        )
        .unwrap();
        let opts = EngineOptions::default();
        let entries = list_raw(path.to_str().unwrap(), &opts).unwrap();
        let contents = decode_memory_sevenz(
            memory_archive_source(path.to_str().unwrap(), &opts),
            &entries,
            &JobControl::new(),
        )
        .unwrap()
        .unwrap();
        assert_eq!(contents.len(), 160);
        let mut first = None;
        for chunk in contents.values() {
            assert_eq!(chunk.decoded().unwrap().as_ref(), vec![42; 1024]);
            match chunk {
                MemoryChunk::Shared { bytes, .. } => {
                    if let Some(previous) = first {
                        assert!(Arc::ptr_eq(previous, bytes));
                    } else {
                        first = Some(bytes);
                    }
                }
                _ => panic!("solid block must be shared"),
            }
        }
        let out = temp.path().join("selected");
        let options = EngineOptions {
            selected: vec!["folder/file-0.txt".into()],
            ..Default::default()
        };
        assert_eq!(
            extract(path.to_str().unwrap(), out.to_str().unwrap(), &options).unwrap(),
            1
        );
        assert_eq!(
            fs::read(out.join("folder/file-0.txt")).unwrap(),
            vec![42; 1024]
        );
        // Preserve all checks even when the corrupted member is not selected.
        let mut bytes = crate::sevenz::memory_test_fixture(false, false, false);
        bytes[32 + 159 * 1024] ^= 1;
        // Recompute pack/folder and outer CRCs so only the unselected file CRC
        // catches corruption after full decoding, rather than an outer checksum.
        let header = 32 + u64::from_le_bytes(bytes[12..20].try_into().unwrap()) as usize;
        let old_crc = crc32fast::hash(&vec![42; 160 * 1024]).to_le_bytes();
        let new_crc = crc32fast::hash(&bytes[32..header]).to_le_bytes();
        let positions = (header..bytes.len() - 3)
            .filter(|&i| bytes[i..i + 4] == old_crc)
            .collect::<Vec<_>>();
        assert_eq!(positions.len(), 2);
        for i in positions {
            bytes[i..i + 4].copy_from_slice(&new_crc);
        }
        let hcrc = crc32fast::hash(&bytes[header..]);
        bytes[28..32].copy_from_slice(&hcrc.to_le_bytes());
        let scrc = crc32fast::hash(&bytes[12..32]);
        bytes[8..12].copy_from_slice(&scrc.to_le_bytes());
        fs::write(&path, bytes).unwrap();
        let badout = temp.path().join("bad");
        assert!(
            extract(path.to_str().unwrap(), badout.to_str().unwrap(), &options)
                .unwrap_err()
                .contains("entry CRC")
        );
        assert!(!badout.exists());
        let mut oversized = entries.clone();
        oversized[0].size = MEMORY_ZIP_FILE_LIMIT + 1;
        assert!(decode_memory_sevenz(
            memory_archive_source(path.to_str().unwrap(), &opts),
            &oversized,
            &JobControl::new()
        )
        .unwrap()
        .is_none());
        let ctl = JobControl::new();
        ctl.cancel();
        assert!(decode_memory_sevenz(
            memory_archive_source(path.to_str().unwrap(), &opts),
            &entries,
            &ctl
        )
        .unwrap_err()
        .contains("cancelled"));
    }

    #[cfg(windows)]
    #[test]
    fn source_preflight_preserves_roots_and_releases_phase_pins() {
        let temp = tempfile::tempdir().unwrap();
        let first = temp.path().join("first");
        let second = temp.path().join("second");
        fs::create_dir_all(first.join("deep")).unwrap();
        fs::create_dir(&second).unwrap();
        fs::write(first.join("deep/a"), b"a").unwrap();
        fs::write(second.join("b"), b"b").unwrap();
        let inputs = vec![first.display().to_string(), second.display().to_string()];
        let result = input_paths(&inputs).unwrap();
        assert_eq!(result, vec![first.clone(), second.clone()]);
        for path in &result {
            validate_tree(path).unwrap();
        }
        fs::rename(&first, temp.path().join("moved")).unwrap();
        fs::rename(temp.path().join("moved"), &first).unwrap();
        let mut guards = SourceValidationGuards::new();
        assert!(guards.pin_directory(&first).unwrap());
        assert!(fs::rename(&first, temp.path().join("blocked")).is_err());
        drop(guards);
        fs::rename(&first, temp.path().join("released")).unwrap();
        fs::rename(temp.path().join("released"), &first).unwrap();
        assert!(input_paths(&[inputs[0].clone(), inputs[0].to_uppercase()])
            .unwrap_err()
            .contains("collide"));
        fs::rename(&first, temp.path().join("after-error")).unwrap();
    }
    #[cfg(windows)]
    #[test]
    fn source_recursive_child_requeries_after_enumeration() {
        let temp = tempfile::tempdir().unwrap();
        let root = temp.path().join("root");
        let outside = temp.path().join("outside");
        fs::create_dir(&root).unwrap();
        fs::create_dir(&outside).unwrap();
        fs::write(outside.join("keep"), b"untouched").unwrap();
        let mut guards = SourceValidationGuards::new();
        guards.validate(&root).unwrap();
        let leaf = root.join("leaf");
        fs::create_dir(&leaf).unwrap();
        let enumerated = fs::read_dir(&root).unwrap().next().unwrap().unwrap();
        assert!(enumerated.metadata().unwrap().is_dir());
        fs::remove_dir(&leaf).unwrap();
        assert!(Command::new("cmd").args(["/C", "mklink", "/J"]).arg(&leaf).arg(&outside).output().unwrap().status.success());
        assert!(guards.validate_child(&enumerated.path()).unwrap_err().contains("linked"));
        assert_eq!(fs::read(outside.join("keep")).unwrap(), b"untouched");
        fs::remove_dir(&leaf).unwrap();
    }
    #[cfg(windows)]
    #[test]
    fn source_leaf_batches_reject_replaced_links_and_validate_new_subtrees() {
        let temp = tempfile::tempdir().unwrap();
        let root = temp.path().join("root");
        let outside = temp.path().join("outside");
        fs::create_dir(&root).unwrap();fs::create_dir(&outside).unwrap();
        let mut guards = SourceValidationGuards::new();guards.validate(&root).unwrap();
        let mut leaves = Vec::new();
        for i in 0..600 {let p=root.join(format!("file-{i}"));fs::write(&p,b"ok").unwrap();leaves.push(p);}
        SourceValidationGuards::validate_leaves(&leaves).unwrap();
        let gone = root.join("gone");
        fs::write(&gone,b"gone").unwrap();
        let mut missing_batch=leaves.clone();missing_batch.push(gone.clone());
        fs::remove_file(&gone).unwrap();
        assert!(SourceValidationGuards::validate_leaves(&missing_batch).is_err());
        assert!(guards.validate_child(&gone).is_err());
        // Previously enumerated file becomes a directory containing a junction.
        fs::remove_file(&leaves[599]).unwrap();fs::create_dir(&leaves[599]).unwrap();
        let link = leaves[599].join("hidden-link");
        assert!(Command::new("cmd").args(["/C", "mklink", "/J"]).arg(&link).arg(&outside).output().unwrap().status.success());
        assert!(SourceValidationGuards::validate_leaves(&leaves).is_err());
        fs::remove_dir(&link).unwrap();
        SourceValidationGuards::validate_leaves(&leaves).unwrap();
        assert!(fs::rename(&root,temp.path().join("blocked")).is_err());
        drop(guards);fs::rename(&root,temp.path().join("released")).unwrap();
    }
    #[cfg(windows)]
    #[test]
    fn process_wait_wakes_on_exit_and_preserves_status() {
        use std::os::windows::process::CommandExt;
        let mut child = Command::new("cmd").args(["/C", "exit", "7"]).creation_flags(0x08000000).spawn().unwrap();
        wait_for_process(&child, Duration::from_secs(10)).unwrap();
        assert_eq!(child.try_wait().unwrap().unwrap().code(), Some(7));
        let start = std::time::Instant::now();
        wait_for_process(&child, Duration::from_secs(2)).unwrap();
        assert!(start.elapsed() < Duration::from_secs(1));
    }
    #[cfg(windows)]
    #[test]
    fn source_preflight_rejects_swapped_links_even_with_budget_or_sharing_fallback() {
        use std::os::windows::fs::OpenOptionsExt;
        let temp = tempfile::tempdir().unwrap();
        let root = temp.path().join("root");
        let outside = temp.path().join("outside");
        fs::create_dir(&root).unwrap();
        fs::create_dir(&outside).unwrap();
        fs::write(outside.join("keep"), b"keep").unwrap();
        let leaf = root.join("leaf");
        fs::create_dir(&leaf).unwrap();
        let enumerated = fs::read_dir(&root).unwrap().next().unwrap().unwrap();
        assert!(enumerated.metadata().unwrap().is_dir());
        fs::remove_dir(&leaf).unwrap();
        let output = Command::new("cmd")
            .args(["/C", "mklink", "/J"])
            .arg(&leaf)
            .arg(&outside)
            .output()
            .unwrap();
        assert!(output.status.success());
        let mut guards = SourceValidationGuards::new();
        assert!(guards.validate(&enumerated.path()).is_err());
        drop(guards);
        let mut guards = SourceValidationGuards::new();
        guards.limit = 0;
        assert!(guards.validate(&root).is_err());
        drop(guards);
        let conflict = fs::OpenOptions::new()
            .access_mode(0x10000)
            .share_mode(7)
            .custom_flags(0x02200000)
            .open(&root)
            .unwrap();
        let mut guards = SourceValidationGuards::new();
        assert!(!guards.pin_directory(&root).unwrap());
        assert!(guards.validate(&root).is_err());
        drop(guards);
        drop(conflict);
        assert!(input_paths(&[leaf.display().to_string()]).is_err());
        assert_eq!(fs::read(outside.join("keep")).unwrap(), b"keep");
        fs::remove_dir(&leaf).unwrap();
        let mut limited = SourceValidationGuards::new();
        limited.limit = 0;
        limited.validate(&root).unwrap();
        drop(limited);
        fs::rename(&root, temp.path().join("released")).unwrap();
    }

    #[cfg(windows)]
    #[test]
    fn merged_verification_requeries_leaf_after_enumeration_replacement() {
        let temp = tempfile::tempdir().unwrap();
        let stage = temp.path().join("stage");
        let outside = temp.path().join("outside");
        fs::create_dir(&stage).unwrap();
        fs::create_dir(&outside).unwrap();
        fs::write(outside.join("keep"), b"untouched").unwrap();
        let leaf = stage.join("leaf");
        fs::create_dir(&leaf).unwrap();
        let enumerated = fs::read_dir(&stage).unwrap().next().unwrap().unwrap();
        assert!(enumerated.metadata().unwrap().is_dir());
        fs::remove_dir(&leaf).unwrap();
        let output = Command::new("cmd")
            .args(["/C", "mklink", "/J"])
            .arg(&leaf)
            .arg(&outside)
            .output()
            .unwrap();
        assert!(
            output.status.success(),
            "{}",
            String::from_utf8_lossy(&output.stderr)
        );
        let mut guards = CheckedDirectories::owned_root(&stage);
        assert!(checked_staged_metadata(&enumerated.path(), &mut guards)
            .unwrap_err()
            .contains("linked decoded"));
        assert_eq!(fs::read(outside.join("keep")).unwrap(), b"untouched");
        drop(guards);
        fs::remove_dir(&leaf).unwrap();
    }
    #[cfg(windows)]
    #[test]
    fn merged_metadata_keeps_directory_order_and_cleans_readonly_error_stage() {
        let (_fixture, path, entries) = memory_zip_fixture();
        let _ = path;
        let mut file = entries[1].clone();
        file.name = "dir/a.txt".into();
        file.size = 3;
        file.attributes = "R".into();
        file.modified = "2021-02-03 04:05:06".into();
        let mut first = entries.last().unwrap().clone();
        first.name = "dir".into();
        first.attributes = "R".into();
        first.modified = String::new();
        let mut second = first.clone();
        second.attributes = String::new();
        second.modified = "2019-01-02 03:04:05".into();
        let listed = vec![first, second, file];
        let expected = expected_tree(&listed).unwrap();
        let stage = tempfile::tempdir().unwrap();
        fs::create_dir(stage.path().join("dir")).unwrap();
        fs::write(stage.path().join("dir/a.txt"), b"abc").unwrap();
        let mut guards = CheckedDirectories::owned_root(stage.path());
        verify_stage_with_metadata(
            stage.path(),
            &expected,
            &JobControl::new(),
            &mut guards,
            Some(&listed),
            None,
        )
        .unwrap();
        use chrono::TimeZone;
        let time: std::time::SystemTime = chrono::Local
            .with_ymd_and_hms(2019, 1, 2, 3, 4, 5)
            .earliest()
            .unwrap()
            .into();
        assert_eq!(
            fs::metadata(stage.path().join("dir"))
                .unwrap()
                .modified()
                .unwrap(),
            time
        );
        assert!(fs::metadata(stage.path().join("dir/a.txt"))
            .unwrap()
            .permissions()
            .readonly());
        assert!(fs::metadata(stage.path().join("dir"))
            .unwrap()
            .permissions()
            .readonly());
        drop(guards);
        stage.close().unwrap();
        let stage = tempfile::tempdir().unwrap();
        let root = stage.path().to_path_buf();
        fs::create_dir(root.join("dir")).unwrap();
        fs::write(root.join("dir/a.txt"), b"abc").unwrap();
        let mut wrong = expected;
        wrong.insert("missing.txt".into(), (false, 1));
        let mut guards = CheckedDirectories::owned_root(&root);
        assert!(verify_stage_with_metadata(
            &root,
            &wrong,
            &JobControl::new(),
            &mut guards,
            Some(&listed),
            None,
        )
        .unwrap_err()
        .contains("missing"));
        assert!(fs::metadata(root.join("dir/a.txt"))
            .unwrap()
            .permissions()
            .readonly());
        drop(guards);
        stage.close().unwrap();
        assert!(!root.exists());
    }

    #[cfg(windows)]
    #[test]
    fn private_relative_metadata_checks_current_leaf_and_keeps_shared_stages_ineligible() {
        use std::os::windows::fs::OpenOptionsExt;
        let t = tempfile::tempdir().unwrap();
        let parent = fs::OpenOptions::new().access_mode(0x200a0).share_mode(3)
            .custom_flags(0x02200000).open(t.path()).unwrap();
        let stage = crate::private_stage::create(t.path(), &parent).unwrap();
        let leaf = stage.path().join("leaf");
        fs::write(&leaf, b"abc").unwrap();
        let mut guards = CheckedDirectories::owned_root(stage.path());
        guards.hold_directory(stage.path().to_owned(), stage.root().try_clone().unwrap(), false);
        assert!(guards.private_metadata_parent(stage.path()).is_none(), "owned_root alone must never enable relative metadata");
        assert!(private_stage_acl_handle(stage.root()).unwrap());
        guards.private_stages.insert(stage.path().to_owned());
        assert!(guards.private_metadata_parent(stage.path()).is_some());
        assert!(fs::rename(stage.path(), t.path().join("swapped")).is_err());
        assert!(fs::OpenOptions::new().access_mode(0x40000000).share_mode(7)
            .custom_flags(0x02200000).open(stage.path()).is_err());
        let stale = fs::read_dir(stage.path()).unwrap().next().unwrap().unwrap();
        assert_eq!(stale.metadata().unwrap().len(), 3);
        fs::write(&leaf, b"changed size").unwrap();
        let current = checked_staged_metadata_with_relative(&leaf, &mut guards, true).unwrap();
        assert_eq!(current.len(), 12);
        let writer = fs::OpenOptions::new().write(true).share_mode(7).open(&leaf).unwrap();
        assert!(crate::private_stage::child_metadata(stage.root(), std::ffi::OsStr::new("leaf")).is_err());
        assert_eq!(checked_staged_metadata_with_relative(&leaf, &mut guards, true).unwrap().len(), 12,
            "native sharing failure must retain the original complete-check path");
        drop(writer);
        let expected = BTreeMap::from([("leaf".to_owned(), (false, 3))]);
        assert!(verify_stage_checked(stage.path(), &expected, &JobControl::new(), &mut guards).is_err());
        let mut readonly = current.permissions(); readonly.set_readonly(true);
        fs::set_permissions(&leaf, readonly).unwrap();
        assert!(checked_staged_metadata_with_relative(&leaf, &mut guards, true).unwrap().permissions().readonly());
        fs::remove_file(&leaf).unwrap();
        fs::create_dir(&leaf).unwrap();
        assert!(checked_staged_metadata_with_relative(&leaf, &mut guards, true).unwrap().is_dir());
        assert!(verify_stage_checked(stage.path(), &expected, &JobControl::new(), &mut guards).is_err());
        fs::remove_dir(&leaf).unwrap();
        let outside = t.path().join("outside"); fs::create_dir(&outside).unwrap();
        fs::write(outside.join("keep"), b"untouched").unwrap();
        let link = Command::new("cmd").args(["/C", "mklink", "/J"]).arg(&leaf).arg(&outside).output().unwrap();
        assert!(link.status.success());
        assert!(checked_staged_metadata_with_relative(&leaf, &mut guards, true).unwrap_err().contains("linked decoded"));
        assert_eq!(fs::read(outside.join("keep")).unwrap(), b"untouched");
        fs::remove_dir(&leaf).unwrap();
        drop(guards);
    }

    #[cfg(windows)]
    #[test]
    fn relative_metadata_rejects_multi_component_and_stream_names() {
        use std::os::windows::fs::OpenOptionsExt;
        let t = tempfile::tempdir().unwrap();
        let parent = fs::OpenOptions::new().access_mode(0x200a0).share_mode(3)
            .custom_flags(0x02200000).open(t.path()).unwrap();
        for name in ["", ".", "..", "child/leaf", "child\\leaf", "file:Zone.Identifier", "nul\0suffix"] {
            assert!(crate::private_stage::child_metadata(&parent, std::ffi::OsStr::new(name)).is_err(), "{name:?}");
        }
    }

    #[cfg(windows)]
    #[test]
    fn committed_permission_pins_really_deny_file_writers_delete_and_replacement() {
        use std::os::windows::fs::OpenOptionsExt;
        let t = tempfile::tempdir().unwrap();
        let root = t.path().join("published"); fs::create_dir(&root).unwrap();
        let file = root.join("file"); fs::write(&file, b"abc").unwrap();
        let expected = BTreeMap::from([("file".to_owned(), (false, 3))]);
        let pins = pin_committed_tree(&root, &expected).unwrap();
        assert!(fs::OpenOptions::new().write(true).share_mode(7).open(&file).is_err());
        assert!(fs::rename(&file, t.path().join("replaced")).is_err());
        assert!(fs::remove_file(&file).is_err());
        assert_eq!(fs::read(&file).unwrap(), b"abc");
        drop(pins);
        fs::write(&file, b"def").unwrap();
        let alias = t.path().join("external-link"); fs::hard_link(&file, &alias).unwrap();
        assert!(pin_committed_tree(&root, &expected).err().unwrap().contains("hard linked"));
    }

    #[cfg(windows)]
    fn private_test_directory(path: &Path) {
        use std::{ffi::c_void, os::windows::ffi::OsStrExt};
        #[link(name = "Advapi32")]
        extern "system" {
            fn ConvertStringSecurityDescriptorToSecurityDescriptorW(
                text: *const u16,
                rev: u32,
                sd: *mut *mut c_void,
                size: *mut u32,
            ) -> i32;
            fn SetFileSecurityW(path: *const u16, info: u32, sd: *mut c_void) -> i32;
        }
        #[link(name = "Kernel32")]
        extern "system" {
            fn LocalFree(ptr: *mut c_void) -> *mut c_void;
        }
        let text = "D:P(A;OICI;FA;;;SY)(A;OICI;FA;;;BA)(A;OICI;FA;;;OW)"
            .encode_utf16()
            .chain(Some(0))
            .collect::<Vec<_>>();
        let mut sd = std::ptr::null_mut();
        assert_ne!(
            unsafe {
                ConvertStringSecurityDescriptorToSecurityDescriptorW(
                    text.as_ptr(),
                    1,
                    &mut sd,
                    std::ptr::null_mut(),
                )
            },
            0
        );
        let name = path
            .as_os_str()
            .encode_wide()
            .chain(Some(0))
            .collect::<Vec<_>>();
        assert_ne!(
            unsafe { SetFileSecurityW(name.as_ptr(), 0x80000004, sd) },
            0
        );
        unsafe {
            LocalFree(sd);
        }
    }
    #[cfg(all(windows, target_pointer_width = "64"))]
    #[test]
    fn directory_transaction_noclobber_and_guard_identity() {
        let temp = tempfile::tempdir().unwrap();
        private_test_directory(temp.path());
        let archive = temp.path().join("a.zip");
        fs::write(&archive, b"PK\x03\x04xx").unwrap();
        let target = temp.path().join("result");
        let mut guards = CheckedDirectories::default();
        let transaction = new_directory_stage(
            archive.to_str().unwrap(),
            &target,
            true,
            &mut guards,
            &[], false,
        )
        .unwrap()
        .unwrap();
        let stage = transaction.stage.unwrap();
        assert!(stage.protected_stage(), "an already-private destination parent must still qualify for same-volume publication");
        let root = transaction.root;
        fs::create_dir(stage.path().join("child")).unwrap();
        fs::write(stage.path().join("child/a"), b"safe").unwrap();
        let mut childguards = CheckedDirectories::owned_root(stage.path());
        childguards.hold_directory(stage.path().to_path_buf(), root.try_clone().unwrap(), false);
        childguards.check(&stage.path().join("child")).unwrap();
        assert!(childguards.pinned(&stage.path().join("child")));
        assert!(fs::rename(stage.path(), temp.path().join("moved")).is_err());
        fs::create_dir(&target).unwrap();
        fs::write(target.join("competitor"), b"keep").unwrap();
        drop(childguards);
        assert!(!rename_directory_noclobber(&root, &target).unwrap());
        assert_eq!(fs::read(target.join("competitor")).unwrap(), b"keep");
        let destination = temp.path().join("committed");
        assert!(rename_directory_noclobber(&root, &destination).unwrap());
        let old = stage.keep();
        fs::create_dir(&old).unwrap();
        fs::write(old.join("replacement"), b"keep").unwrap();
        drop(root);
        assert!(old.join("replacement").exists());
        assert_eq!(fs::read(destination.join("child/a")).unwrap(), b"safe");
    }
    #[cfg(windows)]
    #[test]
    fn directory_transaction_matches_original_acl_metadata_and_shared_parent_is_private() {
        use std::{
            ffi::c_void,
            os::windows::{ffi::OsStrExt, fs::MetadataExt},
        };
        #[link(name = "Advapi32")]
        extern "system" {
            fn GetFileSecurityW(
                path: *const u16,
                info: u32,
                buffer: *mut u8,
                size: u32,
                needed: *mut u32,
            ) -> i32;
            fn ConvertStringSecurityDescriptorToSecurityDescriptorW(
                text: *const u16,
                rev: u32,
                sd: *mut *mut c_void,
                size: *mut u32,
            ) -> i32;
            fn SetFileSecurityW(path: *const u16, info: u32, sd: *mut c_void) -> i32;
        }
        #[link(name = "Kernel32")]
        extern "system" {
            fn LocalFree(ptr: *mut c_void) -> *mut c_void;
        }
        fn wide(p: &Path) -> Vec<u16> {
            p.as_os_str().encode_wide().chain(Some(0)).collect()
        }
        fn dacl(p: &Path) -> Vec<u8> {
            let path = wide(p);
            let mut size = 0;
            unsafe {
                GetFileSecurityW(path.as_ptr(), 4, std::ptr::null_mut(), 0, &mut size);
            }
            let mut out = vec![0; size as usize];
            assert_ne!(
                unsafe { GetFileSecurityW(path.as_ptr(), 4, out.as_mut_ptr(), size, &mut size) },
                0
            );
            out
        }
        fn security(p: &Path, sddl: &str) {
            #[link(name="Advapi32")]
            extern "system" {
                fn SetNamedSecurityInfoW(path:*mut u16, kind:u32, info:u32, owner:*mut c_void, group:*mut c_void, dacl:*mut c_void, sacl:*mut c_void)->u32;
                fn GetSecurityDescriptorDacl(descriptor:*mut c_void,present:*mut i32,dacl:*mut *mut c_void,defaulted:*mut i32)->i32;
            }
            let text = sddl.encode_utf16().chain(Some(0)).collect::<Vec<_>>();
            let mut sd = std::ptr::null_mut();
            assert_ne!(
                unsafe {
                    ConvertStringSecurityDescriptorToSecurityDescriptorW(
                        text.as_ptr(),
                        1,
                        &mut sd,
                        std::ptr::null_mut(),
                    )
                },
                0
            );
            assert_ne!(
                unsafe { SetFileSecurityW(wide(p).as_ptr(), 0x80000004, sd) },
                0
            );
            if sddl.starts_with("D:PAI") {
                let(mut present,mut defaulted,mut acl)=(0,0,std::ptr::null_mut());
                assert_ne!(unsafe {GetSecurityDescriptorDacl(sd,&mut present,&mut acl,&mut defaulted)},0);
                assert_eq!(unsafe {SetNamedSecurityInfoW(wide(p).as_mut_ptr(),1,0x80000004,std::ptr::null_mut(),std::ptr::null_mut(),acl,std::ptr::null_mut())},0);
            }
            unsafe {
                LocalFree(sd);
            }
        }
        let temp = tempfile::tempdir().unwrap();
        let parent = temp.path().join("parent");
        fs::create_dir(&parent).unwrap();
        // Protected complex inheritance, including inherited-only and no-propagate.
        security(
            &parent,
            "D:P(A;OICI;FA;;;SY)(A;OICI;FA;;;BA)(A;OICI;FA;;;OW)(A;OICIIO;GR;;;CO)(A;CINP;GR;;;SY)",
        );
        assert!(private_stage_acl(&parent).unwrap());
        let archive = temp.path().join("fixture.zip");
        let mut writer = zip::ZipWriter::new(File::create(&archive).unwrap());
        use std::io::Write;
        writer
            .start_file(
                "nested/deep/a.txt",
                zip::write::SimpleFileOptions::default().unix_permissions(0o444),
            )
            .unwrap();
        writer.write_all(b"content").unwrap();
        writer
            .add_directory("empty/", zip::write::SimpleFileOptions::default())
            .unwrap();
        writer.finish().unwrap();
        let mut archive_bytes = fs::read(&archive).unwrap();
        let central = archive_bytes
            .windows(4)
            .position(|b| b == b"PK\x01\x02")
            .unwrap();
        archive_bytes[central + 38] |= 1;
        fs::write(&archive, archive_bytes).unwrap();

        let old = parent.join("old");
        fs::create_dir(&old).unwrap();
        let new = parent.join("new");
        let candidate = new_directory_stage(
            archive.to_str().unwrap(),
            &new,
            true,
            &mut CheckedDirectories::default(),
            &[], false,
        )
        .unwrap()
        .expect("private parent must qualify");
        let staged_path = candidate.stage.as_ref().unwrap().path().to_path_buf();
        drop(candidate.root);
        drop(candidate.stage);
        assert!(!staged_path.exists());
        extract(
            archive.to_str().unwrap(),
            old.to_str().unwrap(),
            &EngineOptions::default(),
        )
        .unwrap();
        extract(
            archive.to_str().unwrap(),
            new.to_str().unwrap(),
            &EngineOptions::default(),
        )
        .unwrap();
        let oracle_root = parent.join("oracle");
        fs::create_dir_all(oracle_root.join("nested/deep")).unwrap();
        let oracle_file = oracle_root.join("nested/deep/ordinary.txt");
        fs::write(&oracle_file, b"content").unwrap();
        let created_acl = dacl(&oracle_file);
        fs::rename(&oracle_file, oracle_root.join("nested/deep/a.txt")).unwrap();
        assert_eq!(dacl(&oracle_root.join("nested/deep/a.txt")), created_acl, "ordinary same-parent rename oracle");
        assert_eq!(dacl(&old.join("nested/deep/a.txt")), created_acl, "copy output against ordinary file oracle");
        assert_eq!(dacl(&new.join("nested/deep/a.txt")), created_acl, "directory commit against ordinary file oracle");
        fs::remove_dir_all(&oracle_root).unwrap();
        for rel in ["", "nested", "nested/deep", "nested/deep/a.txt", "empty"] {
            assert_eq!(dacl(&old.join(rel)), dacl(&new.join(rel)), "DACL {rel}");
            if !rel.is_empty() {
                let a = fs::metadata(old.join(rel)).unwrap();
                let b = fs::metadata(new.join(rel)).unwrap();
                assert_eq!(a.file_attributes(), b.file_attributes(), "attributes {rel}");
                if rel == "nested/deep/a.txt" {
                    assert_eq!(a.last_write_time(), b.last_write_time());
                }
            }
        }
        assert!(fs::metadata(new.join("nested/deep/a.txt"))
            .unwrap()
            .permissions()
            .readonly());
        let mut bytes = fs::read(&archive).unwrap();
        let position = {
            let mut z = zip::ZipArchive::new(std::io::Cursor::new(&bytes)).unwrap();
            let position = z.by_index(0).unwrap().data_start().unwrap() as usize;
            position
        };
        bytes[position] ^= 1;
        let broken = temp.path().join("broken.zip");
        fs::write(&broken, bytes).unwrap();
        let failed = parent.join("failed");
        assert!(extract(
            broken.to_str().unwrap(),
            failed.to_str().unwrap(),
            &EngineOptions::default()
        )
        .is_err());
        assert!(!failed.exists());
        assert_eq!(
            fs::read_dir(&parent).unwrap().count(),
            2,
            "failed stage must clean up"
        );
        let deletion = temp.path().join("delete-child");
        fs::create_dir(&deletion).unwrap();
        security(
            &deletion,
            "D:P(A;OICI;FA;;;SY)(A;OICI;FA;;;BA)(A;OICI;FA;;;OW)(A;;0x00000040;;;WD)",
        );
        assert!(!private_stage_acl(&deletion).unwrap());
        let shared = temp.path().join("shared");
        fs::create_dir(&shared).unwrap();
        security(&shared, "D:P(A;OICI;FA;;;WD)");
        assert!(!private_stage_acl(&shared).unwrap());
        assert!(new_directory_stage(archive.to_str().unwrap(), &shared.join("legacy"),
            true, &mut CheckedDirectories::default(), &[], false).unwrap().is_none());
        security(&shared, "D:PAI(A;OICI;FA;;;WD)");
        let candidate = new_directory_stage(
            archive.to_str().unwrap(),
            &shared.join("result"),
            true,
            &mut CheckedDirectories::default(),
            &[], false,
        )
        .unwrap().expect("shared parent must use a private stage");
        assert!(private_stage_acl_handle(&candidate.root).unwrap());
        let stage = candidate.stage.unwrap();
        assert_eq!(stage.path().parent(), Some(shared.as_path()));
        let final_path = shared.join("committed");
        fs::write(stage.path().join("data"), b"verified").unwrap();
        assert!(rename_handle_noclobber_in(&candidate.root, &final_path, Some(&candidate.parent)).unwrap());
        stage.keep();
        let expected=BTreeMap::from([("data".into(),(false,8))]);
        let pins=pin_committed_tree(&final_path,&expected).unwrap();
        crate::private_stage::inherit_tree(&candidate.root, &candidate.parent,&pins).unwrap();
        drop(pins);
        drop(candidate.root);
        let normal = shared.join("normal");
        fs::create_dir(&normal).unwrap();
        fs::write(normal.join("data"), b"verified").unwrap();
        assert_eq!(dacl(&final_path), dacl(&normal));
        assert_eq!(dacl(&final_path.join("data")), dacl(&normal.join("data")));
        let shared_existing=shared.join("existing");
        let shared_new=shared.join("new");
        fs::create_dir(&shared_existing).unwrap();
        for destination in [&shared_existing,&shared_new] {
            extract(archive.to_str().unwrap(),destination.to_str().unwrap(),&EngineOptions::default()).unwrap();
        }
        for rel in ["","nested","nested/deep","nested/deep/a.txt","empty"] {
            assert_eq!(dacl(&shared_existing.join(rel)),dacl(&shared_new.join(rel)),"shared DACL {rel}");
        }
        assert!(fs::metadata(shared_new.join("nested/deep/a.txt")).unwrap().permissions().readonly());
        let failed=shared.join("failed");
        assert!(extract(broken.to_str().unwrap(),failed.to_str().unwrap(),&EngineOptions::default()).is_err());
        assert!(!failed.exists());
        assert_eq!(fs::read_dir(&shared).unwrap().count(),4,"failed shared stage must clean up");
    }

    #[cfg(all(windows, target_pointer_width = "64"))]
    fn memory_test_parent(path: &Path) -> File {
        use std::os::windows::fs::OpenOptionsExt;
        fs::create_dir(path).unwrap();
        let pin = fs::OpenOptions::new().access_mode(0x600a1).share_mode(7)
            .custom_flags(0x02200000).open(path).unwrap();
        crate::private_stage::ordinary_file_publication_test_parent(&pin);
        pin
    }

    #[cfg(all(windows, target_pointer_width = "64"))]
    #[test]
    fn memory_directory_transaction_preserves_verified_bytes_metadata_and_zone() {
        let (fixture, archive, mut entries) = memory_zip_fixture();
        let parent = fixture.path().join("ordinary");
        let _parent = memory_test_parent(&parent);
        let destination = parent.join("result");
        let opts = EngineOptions::default();
        let control = JobControl::new();
        let zone_bytes = b"[ZoneTransfer]\r\nZoneId=3\r\n";
        fs::write(format!("{}:Zone.Identifier", archive.display()), zone_bytes).unwrap();
        let zone = crate::motw::archive_context(&archive).unwrap();
        let files = decode_memory_zip(memory_archive_source(archive.to_str().unwrap(), &opts),
            &entries, &opts, &control).unwrap().unwrap();
        let precise = "2024-12-30 12:34:56.1234567Z";
        entries[0].attributes = "R".into();
        entries[0].modified = precise.into();
        entries.last_mut().unwrap().modified = precise.into();
        let mut output_guards = CheckedDirectories::default();
        let transaction = new_directory_stage(archive.to_str().unwrap(), &destination, opts.selected.is_empty(),
            &mut output_guards, &entries, true).unwrap().expect("ordinary NTFS destination");
        let stage = transaction.stage.unwrap();
        let mut guards = stage.guards(Some(&transaction.root)).unwrap();
        stage_verified_memory(&files, &entries, stage.path(), &mut guards, &control, Some(4)).unwrap();
        let expected = expected_tree(&entries).unwrap();
        verify_stage_with_metadata(stage.path(), &expected, &control, &mut guards, Some(&entries), Some(&zone)).unwrap();
        drop(guards);
        assert!(rename_handle_noclobber_in(&transaction.root, &destination, Some(&transaction.parent)).unwrap());
        stage.keep();
        let pins = pin_committed_tree(&destination, &expected).unwrap();
        crate::private_stage::inherit_tree(&transaction.root, &transaction.parent, &pins).unwrap();
        drop(pins);
        for entry in entries.iter().filter(|entry| !entry.is_dir) {
            let relative = validate_name(&entry.name).unwrap();
            let output = destination.join(&relative);
            assert_eq!(fs::read(&output).unwrap(), files[&path_key(&relative)].decoded().unwrap().as_ref());
            assert_eq!(fs::read(format!("{}:Zone.Identifier", output.display())).unwrap(), zone_bytes);
        }
        let empty_file = destination.join(&entries[0].name);
        let metadata = fs::metadata(&empty_file).unwrap();
        assert!(metadata.permissions().readonly());
        assert_eq!(metadata.modified().unwrap(), archive_modified_time(precise).unwrap());
        assert_eq!(fs::metadata(destination.join("empty")).unwrap().modified().unwrap(), archive_modified_time(precise).unwrap());
        assert_eq!(fs::read_dir(destination.join("empty")).unwrap().count(), 0);
    }

    #[cfg(all(windows, target_pointer_width = "64"))]
    #[test]
    fn memory_directory_transaction_keeps_ineligible_outputs_on_per_file_path() {
        use std::os::windows::{ffi::OsStrExt, fs::MetadataExt};
        #[link(name = "Kernel32")]
        extern "system" { fn SetFileAttributesW(path: *const u16, attrs: u32) -> i32; }
        let (fixture, archive, entries) = memory_zip_fixture();
        let parent = fixture.path().join("ordinary");
        let _parent = memory_test_parent(&parent);
        let target = parent.join("target");
        let candidate = |options: &EngineOptions, items: &[Entry]| {
            new_directory_stage(archive.to_str().unwrap(), &target, options.selected.is_empty(),
                &mut CheckedDirectories::default(), items, true).unwrap()
        };
        let opts = EngineOptions::default();
        assert!(candidate(&opts, &entries).is_some());
        #[link(name = "Advapi32")]
        extern "system" {
            fn ImpersonateSelf(level: i32) -> i32;
            fn RevertToSelf() -> i32;
        }
        struct Revert;
        impl Drop for Revert {
            fn drop(&mut self) { assert_ne!(unsafe { RevertToSelf() }, 0); }
        }
        {
            assert_ne!(unsafe { ImpersonateSelf(2) }, 0);
            let _revert = Revert;
            assert!(candidate(&opts, &entries).is_none(), "keep the effective-token publisher");
        }
        let selected = EngineOptions { selected: vec![entries[0].name.clone()], ..Default::default() };
        assert!(candidate(&selected, &entries).is_none());
        let mut too_large = entries[0].clone();
        too_large.size = u64::MAX / 4;
        assert!(candidate(&opts, &[too_large]).is_none());
        let normal = fs::metadata(&parent).unwrap().file_attributes();
        let wide: Vec<_> = parent.as_os_str().encode_wide().chain(Some(0)).collect();
        assert_ne!(unsafe { SetFileAttributesW(wide.as_ptr(), normal | 0x2000) }, 0);
        assert!(candidate(&opts, &entries).is_none(), "preserve inherited non-indexed attribute");
        assert_ne!(unsafe { SetFileAttributesW(wide.as_ptr(), normal) }, 0);
        private_test_directory(&parent); // Legacy, non-automatic DACL.
        assert!(candidate(&opts, &entries).is_none());
        fs::create_dir(&target).unwrap();
        assert!(candidate(&opts, &entries).is_none());
    }

    #[cfg(all(windows, target_pointer_width = "64"))]
    #[test]
    fn memory_directory_transaction_cancellation_and_invalid_bytes_keep_destination_absent() {
        let (fixture, archive, mut entries) = memory_zip_fixture();
        let parent = fixture.path().join("ordinary");
        let _parent = memory_test_parent(&parent);
        let destination = parent.join("result");
        let opts = EngineOptions::default();
        let control = JobControl::new();
        let mut files = decode_memory_zip(memory_archive_source(archive.to_str().unwrap(), &opts),
            &entries, &opts, &control).unwrap().unwrap();
        let previous = path_key(&validate_name(&entries[0].name).unwrap());
        let empty = files.remove(&previous).unwrap();
        entries[0].name = "readonly-at-root.txt".into();
        entries[0].attributes = "R".into();
        files.insert(path_key(Path::new(&entries[0].name)), empty);
        let abandoned;
        {
            let transaction = new_directory_stage(archive.to_str().unwrap(), &destination, opts.selected.is_empty(),
                &mut CheckedDirectories::default(), &entries, true).unwrap().unwrap();
            let stage = transaction.stage.as_ref().unwrap();
            abandoned = stage.path().to_path_buf();
            let mut guards = stage.guards(Some(&transaction.root)).unwrap();
            let cancelled = JobControl::new();
            cancelled.cancel();
            assert!(stage_verified_memory(&files, &entries, stage.path(), &mut guards, &cancelled, Some(1))
                .unwrap_err().contains("cancelled"));
            assert_eq!(fs::read_dir(stage.path()).unwrap().count(), 0);
            entries[2].size += 1;
            assert!(stage_verified_memory(&files, &entries, stage.path(), &mut guards, &control, Some(1))
                .unwrap_err().contains("length"));
            assert!(stage.path().join(&entries[0].name).is_file());
        }
        assert!(!abandoned.exists());
        assert!(!destination.exists());
    }

    #[cfg(all(windows, target_pointer_width = "64"))]
    #[test]
    fn failed_parallel_memory_writes_leave_private_stage_and_hard_link_safe() {
        let (fixture, archive, entries) = memory_zip_fixture();
        let parent = fixture.path().join("ordinary");
        let _parent = memory_test_parent(&parent);
        let destination = parent.join("result");
        let sentinel = fixture.path().join("sentinel.txt");
        fs::write(&sentinel, b"unchanged").unwrap();
        let opts = EngineOptions::default();
        let ctl = JobControl::new();
        let files = decode_memory_zip(memory_archive_source(archive.to_str().unwrap(), &opts),
            &entries, &opts, &ctl).unwrap().unwrap();
        let abandoned;
        {
            let transaction = new_directory_stage(archive.to_str().unwrap(), &destination, opts.selected.is_empty(),
                &mut CheckedDirectories::default(), &entries, true).unwrap().unwrap();
            let stage = transaction.stage.as_ref().unwrap();
            abandoned = stage.path().to_path_buf();
            fs::create_dir(stage.path().join("folder")).unwrap();
            fs::hard_link(&sentinel, stage.path().join("folder/file-080.txt")).unwrap();
            let mut guards = stage.guards(Some(&transaction.root)).unwrap();
            assert!(stage_verified_memory(&files, &entries, stage.path(), &mut guards, &ctl, Some(4)).is_err());
        }
        assert_eq!(fs::read(&sentinel).unwrap(), b"unchanged");
        assert!(!abandoned.exists(), "all worker handles must close before cleanup");
        assert!(!destination.exists());
    }

    #[cfg(all(windows, target_pointer_width = "64"))]
    #[test]
    fn memory_directory_transaction_real_extract_matches_existing_target() {
        use std::os::windows::fs::MetadataExt;
        let (fixture, archive, entries) = memory_zip_fixture();
        let parent = fixture.path().join("ordinary");
        let _parent = memory_test_parent(&parent);
        let new = parent.join("new");
        let existing = parent.join("existing");
        fs::create_dir(&existing).unwrap();
        for destination in [&new, &existing] {
            assert_eq!(extract(archive.to_str().unwrap(), destination.to_str().unwrap(),
                &EngineOptions::default()).unwrap(), 160);
        }
        for entry in &entries {
            let path = validate_name(&entry.name).unwrap();
            let a = new.join(&path);
            let b = existing.join(&path);
            let ma = fs::metadata(&a).unwrap();
            let mb = fs::metadata(&b).unwrap();
            assert_eq!(ma.file_attributes(), mb.file_attributes());
            assert_eq!(ma.modified().unwrap(), mb.modified().unwrap());
            if !entry.is_dir { assert_eq!(fs::read(&a).unwrap(), fs::read(&b).unwrap()); }
        }
    }

    fn memory_zip_fixture() -> (tempfile::TempDir, PathBuf, Vec<Entry>) {
        use std::io::Write;
        let temp = tempfile::tempdir().unwrap();
        let path = temp.path().join("fixture.zip");
        let mut zip = zip::ZipWriter::new(File::create(&path).unwrap());
        let options = zip::write::SimpleFileOptions::default()
            .compression_method(zip::CompressionMethod::Stored);
        let mut entries = Vec::new();
        for i in 0..160 {
            let name = format!("folder/file-{i:03}.txt");
            let data = if i == 0 { vec![] } else { vec![i as u8; 3073] };
            zip.start_file(&name, options).unwrap();
            zip.write_all(&data).unwrap();
            entries.push(Entry { created: String::new(), accessed: String::new(),
                size_known: true,
                name,
                size: data.len() as u64,
                packed_size: data.len() as u64,
                is_dir: false,
                crc: format!("{:08X}", crc32fast::hash(&data)),
                encrypted: false,
                modified: String::new(),
                method: "Store".into(),
                comment: String::new(),
                attributes: String::new(),
            });
        }
        zip.add_directory("empty/", options).unwrap();
        entries.push(Entry { created: String::new(), accessed: String::new(),
            size_known: true,
            name: "empty/".into(),
            size: 0,
            packed_size: 0,
            is_dir: true,
            crc: "00000000".into(),
            encrypted: false,
            modified: String::new(),
            method: "Store".into(),
            comment: String::new(),
            attributes: String::new(),
        });
        zip.finish().unwrap();
        (temp, path, entries)
    }
    #[cfg(windows)]
    #[test]
    fn verified_memory_claim_preserves_competitors_links_cancel_and_rolls_back_bad_names() {
        use std::io::Write;
        use std::os::windows::process::CommandExt;
        for mode in 0..5 {
            let (temp,archive,_)=memory_zip_fixture();
            if mode==3 {
                let mut writer=zip::ZipWriter::new(File::create(&archive).unwrap());
                let options=zip::write::SimpleFileOptions::default().compression_method(zip::CompressionMethod::Stored);
                for i in 0..128 {writer.start_file(format!("folder/file-{i:03}.txt"),options).unwrap();writer.write_all(b"safe payload").unwrap();}
                writer.start_file("z".repeat(256),options).unwrap();writer.write_all(b"invalid component length").unwrap();writer.finish().unwrap();
            }
            let original=fs::read(&archive).unwrap();let dest=temp.path().join("output");
            let foreign=temp.path().join("foreign");fs::create_dir(&foreign).unwrap();fs::write(foreign.join("sentinel"),b"foreign preserved").unwrap();
            let ctl=JobControl::new();let cancel=ctl.clone();let target=dest.clone();let outside=foreign.clone();
            let reached=std::rc::Rc::new(std::cell::Cell::new(false));let flag=reached.clone();
            BEFORE_VERIFIED_MEMORY_CLAIM.with(|hook|*hook.borrow_mut()=Some(Box::new(move || {
                flag.set(true);
                match mode {
                    0=>{fs::create_dir(&target).unwrap();fs::write(target.join("sentinel"),b"competitor preserved").unwrap();},
                    1=>{let status=std::process::Command::new("cmd.exe").args(["/c","mklink","/J"]).arg(&target).arg(&outside).creation_flags(0x08000000).output().unwrap();assert!(status.status.success(),"junction fixture failed");},
                    2=>cancel.cancel(),
                    _=>{},
                }
            })));
            let result=extract_with_control(archive.to_str().unwrap(),dest.to_str().unwrap(),&EngineOptions::default(),&ctl);
            BEFORE_VERIFIED_MEMORY_CLAIM.with(|hook|hook.borrow_mut().take());
            assert!(reached.get(),"must exercise verified full-memory claim");
            if mode==4 {assert_eq!(result.unwrap(),160);assert_eq!(fs::read(dest.join("folder/file-001.txt")).unwrap(),vec![1;3073]);}
            else {
                assert!(result.is_err());
                match mode {
                    0=>{assert_eq!(fs::read(dest.join("sentinel")).unwrap(),b"competitor preserved");assert_eq!(fs::read_dir(&dest).unwrap().count(),1);},
                    1=>{assert_eq!(fs::read(dest.join("sentinel")).unwrap(),b"foreign preserved");fs::remove_dir(&dest).unwrap();},
                    _=>assert!(!dest.exists(),"failed owned claim must roll back its outputs"),
                }
            }
            assert_eq!(fs::read(&archive).unwrap(),original);
            assert_eq!(fs::read(foreign.join("sentinel")).unwrap(),b"foreign preserved");
            assert_eq!(fs::read_dir(&foreign).unwrap().count(),1);
        }
    }

    #[cfg(all(windows, target_pointer_width = "64"))]
    #[test]
    fn selected_zip_directory_commit_verifies_unselected_files_and_preserves_zone() {
        let (fixture, archive, entries) = memory_zip_fixture();
        let parent = fixture.path().join("ordinary");
        let _parent = memory_test_parent(&parent);
        let destination = parent.join("out");
        let zone = b"[ZoneTransfer]\r\nZoneId=3\r\n";
        fs::write(format!("{}:Zone.Identifier", archive.display()), zone).unwrap();
        let selected = entries.iter().take(128).map(|entry| entry.name.clone())
            .chain(std::iter::once("empty".into())).collect();
        let opts = EngineOptions { selected, ..Default::default() };
        let unpack = |dest: &Path| extract(archive.to_str().unwrap(), dest.to_str().unwrap(), &opts);
        assert_eq!(unpack(&destination).unwrap(), 128);
        assert!(destination.join("empty").is_dir());
        assert_eq!(fs::read_dir(destination.join("folder")).unwrap().count(), 128);
        for index in 0..128 {
            let path = destination.join(&entries[index].name);
            let bytes = fs::read(&path).unwrap();
            assert_eq!(bytes.len() as u64, entries[index].size);
            assert!(bytes.iter().all(|byte| *byte == index as u8));
            assert_eq!(fs::read(format!("{}:Zone.Identifier", path.display())).unwrap(), zone);
        }
        assert!(unpack(&destination).is_err());
        let cancelled_dest = parent.join("cancelled");
        let ctl = JobControl::new();
        let cancellable = EngineOptions { control: Some(ctl.clone()), ..opts.clone() };
        std::thread::scope(|scope| {
            let worker = scope.spawn(|| extract(archive.to_str().unwrap(), cancelled_dest.to_str().unwrap(), &cancellable));
            while !worker.is_finished() {
                if ctl.snapshot().phase == "extracting" {
                    ctl.cancel();
                    break;
                }
                std::thread::yield_now();
            }
            assert!(worker.join().unwrap().unwrap_err().contains("cancelled"));
        });
        assert!(!cancelled_dest.exists());
        let mut archive_bytes = fs::read(&archive).unwrap();
        let corrupt_at = archive_bytes.windows(32).position(|slice| slice == [159; 32]).unwrap();
        archive_bytes[corrupt_at] ^= 1;
        fs::write(&archive, archive_bytes).unwrap();
        let corrupt_dest = parent.join("corrupt");
        assert!(unpack(&corrupt_dest).is_err());
        assert!(!corrupt_dest.exists());
        assert_eq!(fs::read_dir(&parent).unwrap().count(), 1);
    }
    #[test]
    fn selected_zip_streams_large_unselected_data_without_staging_it() {
        use std::io::Write;
        let temp=tempfile::tempdir().unwrap();
        let archive=temp.path().join("large.zip");
        let mut writer=zip::ZipWriter::new(File::create(&archive).unwrap());
        let options=zip::write::SimpleFileOptions::default().compression_method(zip::CompressionMethod::Deflated);
        writer.start_file("keep/a.txt",options).unwrap();
        writer.write_all(b"selected content").unwrap();
        writer.start_file("unselected.bin",options).unwrap();
        let bytes=vec![17;1024*1024];
        for _ in 0..72 {writer.write_all(&bytes).unwrap();}
        writer.finish().unwrap();
        let opts=EngineOptions {selected:vec!["keep".into()],..Default::default()};
        let entries=list_raw(archive.to_str().unwrap(),&opts).unwrap();
        let stage=tempfile::tempdir().unwrap();
        let mut guards=CheckedDirectories::owned_root(stage.path());
        assert!(decode_selected_zip(locked_archive_source(archive.to_str().unwrap(),&opts,u32::MAX as u64-1),
            &entries,&opts,stage.path(),&mut guards,&JobControl::new()).unwrap());
        assert_eq!(fs::read(stage.path().join("keep/a.txt")).unwrap(),b"selected content");
        assert!(!stage.path().join("unselected.bin").exists());
        assert_eq!(fs::read_dir(stage.path()).unwrap().count(),1);
        let output=temp.path().join("output");
        extract(archive.to_str().unwrap(),output.to_str().unwrap(),&opts).unwrap();
        assert_eq!(fs::read(output.join("keep/a.txt")).unwrap(),b"selected content");
        assert!(!output.join("unselected.bin").exists());
    }
    #[test]
    fn decoder_thread_limit_is_forwarded_and_invalid_zero_rejected() {
        let opts=EngineOptions{threads:Some(3),..Default::default()};
        for command in ["x","e","t"] {
            assert!(base(command,&opts).unwrap().contains(&"-mmt=3".to_owned()));
        }
        assert!(!base("x",&EngineOptions::default()).unwrap().iter().any(|a|a.starts_with("-mmt")));
        assert!(base("x",&EngineOptions{threads:Some(0),..Default::default()}).is_err());
    }
    #[test]
    fn selected_zip_stream_preserves_unselected_crc_failure_and_no_publication() {
        let (temp,path,entries)=memory_zip_fixture();
        let position={let mut z=zip::ZipArchive::new(File::open(&path).unwrap()).unwrap();
            let offset=z.by_index(159).unwrap().data_start().unwrap();offset};
        let mut data=fs::read(&path).unwrap();data[position as usize]^=1;fs::write(&path,data).unwrap();
        let opts=EngineOptions{selected:vec![entries[1].name.clone()],..Default::default()};
        let stage=tempfile::tempdir().unwrap();
        let result=decode_selected_zip(locked_archive_source(path.to_str().unwrap(),&opts,u32::MAX as u64-1),
            &entries,&opts,stage.path(),&mut CheckedDirectories::owned_root(stage.path()),&JobControl::new());
        assert!(result.unwrap_err().contains("ZIP"));
        let output=temp.path().join("output");
        assert!(extract(path.to_str().unwrap(),output.to_str().unwrap(),&opts).is_err());
        assert!(!output.exists());
    }
    #[test]
    fn selected_zip_stream_preserves_empty_directories_and_cancel() {
        let (_temp,path,entries)=memory_zip_fixture();
        let opts=EngineOptions{selected:vec!["empty/".into()],..Default::default()};
        let stage=tempfile::tempdir().unwrap();
        assert!(decode_selected_zip(locked_archive_source(path.to_str().unwrap(),&opts,u32::MAX as u64-1),
            &entries,&opts,stage.path(),&mut CheckedDirectories::owned_root(stage.path()),&JobControl::new()).unwrap());
        assert!(stage.path().join("empty").is_dir());
        assert_eq!(fs::read_dir(stage.path()).unwrap().count(),1);
        let ctl=JobControl::new();ctl.cancelled.store(true,Ordering::Release);
        assert!(decode_selected_zip(locked_archive_source(path.to_str().unwrap(),&opts,u32::MAX as u64-1),
            &entries,&opts,stage.path(),&mut CheckedDirectories::owned_root(stage.path()),&ctl).is_err());
    }
    #[test]
    fn selected_zip_view_sequential_and_random_reads_stay_inside_range() {
        let temp = tempfile::tempdir().unwrap();
        let path = temp.path().join("view");
        fs::write(&path, b"prefix0123456789suffix").unwrap();
        let mut view = SelectedZipView { source: File::open(path).unwrap(), start: 6,
            length: 10, position: 0, cache_start: 0, cache: Vec::with_capacity(128 * 1024) };
        let mut bytes = [0; 3];
        view.read_exact(&mut bytes).unwrap(); assert_eq!(&bytes, b"012");
        view.read_exact(&mut bytes).unwrap(); assert_eq!(&bytes, b"345");
        view.seek(SeekFrom::Current(-4)).unwrap();
        view.read_exact(&mut bytes).unwrap(); assert_eq!(&bytes, b"234");
        view.seek(SeekFrom::End(-2)).unwrap();
        assert_eq!(view.read(&mut bytes).unwrap(), 2); assert_eq!(&bytes[..2], b"89");
        assert_eq!(view.read(&mut bytes).unwrap(), 0);
        assert!(view.seek(SeekFrom::End(1)).is_err());
        assert!(view.seek(SeekFrom::Start(u64::MAX)).is_err());
        assert_eq!(view.position, 10);
        view.seek(SeekFrom::Start(0)).unwrap();
        assert!(view.seek(SeekFrom::Current(-1)).is_err());
        view.read_exact(&mut bytes).unwrap(); assert_eq!(&bytes, b"012");
    }
    #[test]
    fn selected_zip_cache_crosses_windows_and_never_exposes_prefix_or_suffix() {
        let temp = tempfile::tempdir().unwrap();
        let path = temp.path().join("cached");
        let payload: Vec<u8> = (0..300_001).map(|i| (i % 251) as u8).collect();
        let mut data = b"prefix".to_vec(); data.extend(&payload); data.extend(b"suffix");
        fs::write(&path, data).unwrap();
        let mut view = SelectedZipView { source: File::open(path).unwrap(), start: 6,
            length: payload.len() as u64, position: 0, cache_start: 0, cache: Vec::with_capacity(128 * 1024) };
        for (offset, size) in [(0, 200_000), (131_070, 17), (8, 10), (299_990, 11), (0, 300_001)] {
            view.seek(SeekFrom::Start(offset as u64)).unwrap();
            let mut bytes = vec![0; size]; view.read_exact(&mut bytes).unwrap();
            assert_eq!(bytes, payload[offset..offset + size]);
            assert!(view.cache.len() <= 128 * 1024);
            assert!(view.cache.capacity() <= 128 * 1024);
        }
        let mut end = [0; 20]; assert_eq!(view.read(&mut end).unwrap(), 0);
        assert_eq!(view.read(&mut []).unwrap(), 0);
    }
    #[test]
    fn selected_embedded_zip_keeps_only_selected_and_verifies_every_crc() {
        for corrupt in [false, true] {
            let (temp, path, entries) = memory_zip_fixture();
            let mut data = fs::read(&path).unwrap();
            if corrupt {
                let mut zip = zip::ZipArchive::new(std::io::Cursor::new(&data)).unwrap();
                let offset = zip.by_index(159).unwrap().data_start().unwrap();
                drop(zip);
                data[offset as usize] ^= 1;
            }
            let mut embedded = vec![b'X'; 8192]; embedded.extend(data); embedded.extend(b"tail");
            fs::write(&path, embedded).unwrap();
            let opts = EngineOptions { selected: vec![entries[1].name.clone()], ..Default::default() };
            let stage = tempfile::tempdir().unwrap();
            let result = decode_selected_zip(locked_archive_source(path.to_str().unwrap(), &opts, u32::MAX as u64-1),
                &entries, &opts, stage.path(), &mut CheckedDirectories::owned_root(stage.path()), &JobControl::new());
            if corrupt {
                assert!(result.unwrap_err().contains("ZIP"));
                let output = temp.path().join("output");
                assert!(extract(path.to_str().unwrap(), output.to_str().unwrap(), &opts).is_err());
                assert!(!output.exists());
            } else {
                assert!(result.unwrap());
                assert!(stage.path().join(&entries[1].name).is_file());
                assert!(!stage.path().join(&entries[159].name).exists());
                #[cfg(windows)]
                fs::write(format!("{}:Zone.Identifier", path.display()), b"[ZoneTransfer]\r\nZoneId=3\r\n").unwrap();
                let output = temp.path().join("success");
                extract(path.to_str().unwrap(), output.to_str().unwrap(), &opts).unwrap();
                assert_eq!(fs::read(output.join(&entries[1].name)).unwrap(), fs::read(stage.path().join(&entries[1].name)).unwrap());
                assert!(!output.join(&entries[159].name).exists());
                #[cfg(windows)]
                assert!(fs::read_to_string(format!("{}:Zone.Identifier", output.join(&entries[1].name).display())).unwrap().contains("ZoneId=3"));
                let cancelled = JobControl::new(); cancelled.cancel();
                assert!(decode_selected_zip(locked_archive_source(path.to_str().unwrap(), &opts, u32::MAX as u64-1),
                    &entries, &opts, stage.path(), &mut CheckedDirectories::owned_root(stage.path()), &cancelled).is_err());
            }
        }
    }
    #[test]
    fn selected_embedded_zip_header_disagreement_falls_back_without_output() {
        for mutate in [0, 1, 2] {
            let (_temp, path, entries) = memory_zip_fixture();
            let mut data = fs::read(&path).unwrap();
            let cd = data.windows(4).position(|p| p == b"PK\x01\x02").unwrap();
            match mutate {
                0 => data[cd + 16] ^= 1, // central/local CRC disagreement
                1 => data[cd + 8] |= 8, // descriptor flag
                _ => data[cd + 42..cd + 46].copy_from_slice(&1u32.to_le_bytes()),
            }
            let mut embedded = vec![b'X'; 8192]; embedded.extend(data); embedded.extend(b"tail");
            fs::write(&path, embedded).unwrap();
            let opts = EngineOptions { selected: vec![entries[1].name.clone()], ..Default::default() };
            let stage = tempfile::tempdir().unwrap();
            assert!(!decode_selected_zip(locked_archive_source(path.to_str().unwrap(), &opts, u32::MAX as u64-1),
                &entries, &opts, stage.path(), &mut CheckedDirectories::owned_root(stage.path()), &JobControl::new()).unwrap());
            assert_eq!(fs::read_dir(stage.path()).unwrap().count(), 0);
        }
    }
    #[test]
    fn selected_zip_unknown_layout_falls_back_without_writing() {
        let (_temp,path,entries)=memory_zip_fixture();
        let mut data=fs::read(&path).unwrap();
        // Unsupported descriptor flag must never be guessed by this path.
        let offset=data.windows(4).position(|b|b==b"PK\x01\x02").unwrap();
        data[offset+8]|=8;
        fs::write(&path,data).unwrap();
        let opts=EngineOptions{selected:vec![entries[1].name.clone()],..Default::default()};
        let stage=tempfile::tempdir().unwrap();
        assert!(!decode_selected_zip(locked_archive_source(path.to_str().unwrap(),&opts,u32::MAX as u64-1),
            &entries,&opts,stage.path(),&mut CheckedDirectories::owned_root(stage.path()),&JobControl::new()).unwrap());
        assert_eq!(fs::read_dir(stage.path()).unwrap().count(),0);
    }
    fn packed_zip_fixture() -> (tempfile::TempDir, PathBuf, Vec<Entry>) {
        use std::io::Write;
        let (temp, path, mut entries) = memory_zip_fixture();
        let mut zip = zip::ZipWriter::new(File::create(&path).unwrap());
        let options = zip::write::SimpleFileOptions::default()
            .compression_method(zip::CompressionMethod::Deflated);
        for (i, entry) in entries.iter_mut().enumerate() {
            if entry.is_dir {
                zip.add_directory(&entry.name, options).unwrap();
                continue;
            }
            let data = if i == 0 { vec![] } else { vec![i as u8; 128 * 1024] };
            zip.start_file(&entry.name, options).unwrap();
            zip.write_all(&data).unwrap();
            entry.size = data.len() as u64;
            entry.crc = format!("{:08X}", crc32fast::hash(&data));
            entry.method = "Deflate".into();
        }
        zip.finish().unwrap();
        (temp, path, entries)
    }

    #[test]
    fn packed_zip_retains_one_compact_snapshot_and_publishes_exact_members() {
        let (_temp, path, entries) = packed_zip_fixture();
        let opts = EngineOptions::default();
        let files = decode_memory_zip(memory_archive_source(path.to_str().unwrap(), &opts),
            &entries, &opts, &JobControl::new()).unwrap().unwrap();
        let mut backing = None;
        for (i, entry) in entries.iter().filter(|e| !e.is_dir).enumerate() {
            let chunk = &files[&path_key(&validate_name(&entry.name).unwrap())];
            let MemoryChunk::VerifiedDeflate { archive, .. } = chunk else { panic!("packed branch not used") };
            assert!(archive.capacity() < 1024 * 1024);
            if let Some(previous) = backing { assert!(Arc::ptr_eq(previous, archive)); }
            backing = Some(archive);
            assert_eq!(chunk.decoded().unwrap().as_ref(), if i == 0 { vec![] } else { vec![i as u8; 128 * 1024] });
        }
        let out = tempfile::tempdir().unwrap();
        assert_eq!(publish_staged_files_parallel(&entries.iter().collect::<Vec<_>>(), out.path(),
            StagedContents::Memory(&files), &JobControl::new(), &mut CheckedDirectories::default(),
            None, None, "error", Some(1), None, None).unwrap(), 160);
        for (i, entry) in entries.iter().filter(|e| !e.is_dir).enumerate() {
            assert_eq!(fs::read(out.path().join(&entry.name)).unwrap(),
                if i == 0 { vec![] } else { vec![i as u8; 128 * 1024] });
        }
        assert!(out.path().join("empty").is_dir());
        // Already-cancelled work must not decode or materialize any member.
        let cancelled = JobControl::new();
        cancelled.cancel();
        let stage = tempfile::tempdir().unwrap();
        assert!(stage_verified_memory(&files, &entries, stage.path(),
            &mut CheckedDirectories::owned_root(stage.path()), &cancelled, Some(4)).is_err());
        assert_eq!(fs::read_dir(stage.path()).unwrap().count(), 0);
    }

    #[cfg(all(windows, target_pointer_width = "64"))]
    #[test]
    fn packed_zip_real_extract_cancellation_rolls_back_published_members() {
        let (fixture, archive, _) = packed_zip_fixture();
        let parent = fixture.path().join("ordinary");
        let _parent = memory_test_parent(&parent);
        let destination = parent.join("cancelled");
        let ctl = JobControl::new();
        let opts = EngineOptions { control: Some(ctl.clone()), ..Default::default() };
        let mut saw_published = false;
        std::thread::scope(|scope| {
            let worker = scope.spawn(|| extract(archive.to_str().unwrap(), destination.to_str().unwrap(), &opts));
            while !worker.is_finished() {
                if fs::read_dir(destination.join("folder")).is_ok_and(|items|
                    items.filter_map(Result::ok).any(|item| item.file_name().to_string_lossy().starts_with("file-"))) {
                    saw_published = true;
                    ctl.cancel();
                    break;
                }
                std::thread::yield_now();
            }
            assert!(worker.join().unwrap().unwrap_err().contains("cancelled"));
        });
        assert!(saw_published, "must cancel after public file creation");
        assert!(!destination.exists(), "unchanged partial target must be removed");
        assert_eq!(fs::read_dir(&parent).unwrap().count(), 0, "no private scratch remains");
    }

    #[test]
    fn packed_zip_rejects_late_corruption_before_any_output() {
        let (_temp, path, entries) = packed_zip_fixture();
        let mut bytes = fs::read(&path).unwrap();
        let mut cursor = 0;
        for i in 0..160 {
            assert_eq!(&bytes[cursor..cursor + 4], b"PK\x03\x04");
            let data = cursor + 30 + zip_u16(&bytes, cursor + 26) as usize
                + zip_u16(&bytes, cursor + 28) as usize;
            if i == 159 { bytes[data] ^= 1; break; }
            cursor = data + zip_u32(&bytes, cursor + 18) as usize;
        }
        fs::write(&path, bytes).unwrap();
        let opts = EngineOptions::default();
        assert!(decode_memory_zip(memory_archive_source(path.to_str().unwrap(), &opts),
            &entries, &opts, &JobControl::new()).is_err());
        let out = path.parent().unwrap().join("must-not-exist");
        assert!(extract(path.to_str().unwrap(), out.to_str().unwrap(), &opts).is_err());
        assert!(!out.exists());
    }

    #[test]
    fn bounded_zip_memory_verifies_all_bytes_and_preserves_empty_entries() {
        let (_temp, path, entries) = memory_zip_fixture();
        let contents = decode_memory_zip(
            memory_archive_source(path.to_str().unwrap(), &EngineOptions::default()),
            &entries,
            &EngineOptions::default(),
            &JobControl::new(),
        )
        .unwrap()
        .unwrap();
        assert_eq!(contents.len(), 160);
        assert!(contents["folder/file-000.txt"].is_empty());
        assert_eq!(contents["folder/file-159.txt"].decoded().unwrap().as_ref(), vec![159; 3073]);
        assert!(contents.values().map(|v| v.capacity() as u64).sum::<u64>() <= MEMORY_ZIP_LIMIT);
        let out = tempfile::tempdir().unwrap();
        let refs = entries.iter().collect::<Vec<_>>();
        let mut guard = CheckedDirectories::default();
        assert_eq!(
            publish_staged_files_parallel(
                &refs,
                out.path(),
                StagedContents::Memory(&contents),
                &JobControl::new(),
                &mut guard,
                None, None, "error", Some(2), None, None
            )
            .unwrap(),
            160
        );
        assert!(out.path().join("empty").is_dir());
        assert_eq!(
            fs::read(out.path().join("folder/file-159.txt")).unwrap(),
            vec![159; 3073]
        );
    }
    #[test]
    fn selected_memory_zip_retains_only_published_payload() {
        let (_temp, path, entries) = memory_zip_fixture();
        let opts = EngineOptions { selected: vec!["folder/file-031.txt".into()], ..Default::default() };
        let contents = decode_memory_zip(
            memory_archive_source(path.to_str().unwrap(), &opts),
            &entries, &opts, &JobControl::new(),
        ).unwrap().unwrap();
        assert_eq!(contents.len(), 1);
        assert_eq!(contents["folder/file-031.txt"].decoded().unwrap().as_ref(), vec![31; 3073]);
    }
    #[test]
    fn bounded_zip_memory_crc_failure_is_error_not_fallback_even_when_unselected() {
        let (_temp, path, entries) = memory_zip_fixture();
        let mut bytes = fs::read(&path).unwrap();
        let mut cursor = 0;
        for i in 0..160 {
            assert_eq!(&bytes[cursor..cursor + 4], b"PK\x03\x04");
            let data = cursor
                + 30
                + zip_u16(&bytes, cursor + 26) as usize
                + zip_u16(&bytes, cursor + 28) as usize;
            if i == 159 {
                bytes[data] ^= 1;
                break;
            }
            cursor = data + zip_u32(&bytes, cursor + 18) as usize;
        }
        fs::write(&path, bytes).unwrap();
        let options = EngineOptions {
            selected: vec!["folder/file-001.txt".into()],
            ..Default::default()
        };
        let error = decode_memory_zip(
            memory_archive_source(path.to_str().unwrap(), &options),
            &entries,
            &options,
            &JobControl::new(),
        )
        .unwrap_err();
        assert!(
            error.contains("integrity") || error.contains("CRC"),
            "{error}"
        );
        let out = path.parent().unwrap().join("must-not-exist");
        assert!(extract(path.to_str().unwrap(), out.to_str().unwrap(), &options).is_err());
        assert!(
            !out.exists(),
            "no selected content may publish before all entries verify"
        );
        fs::create_dir_all(out.join("folder")).unwrap();
        fs::write(out.join("folder/file-001.txt"), b"preserve existing").unwrap();
        let options = EngineOptions {
            overwrite: "skip".into(),
            ..options
        };
        assert!(extract(path.to_str().unwrap(), out.to_str().unwrap(), &options).is_err());
        assert_eq!(
            fs::read(out.join("folder/file-001.txt")).unwrap(),
            b"preserve existing"
        );
        assert_eq!(fs::read_dir(out.join("folder")).unwrap().count(), 1);
    }
    #[test]
    fn bounded_zip_memory_budget_password_codepage_and_header_mismatch_fall_back() {
        let (_temp, path, mut entries) = memory_zip_fixture();
        for options in [
            EngineOptions {
                password: Some("password".into()),
                ..Default::default()
            },
            EngineOptions {
                codepage: Some(936),
                ..Default::default()
            },
        ] {
            assert!(memory_archive_source(path.to_str().unwrap(), &options).is_none());
        }
        entries[0].size = MEMORY_ZIP_FILE_LIMIT + 1;
        assert!(decode_memory_zip(
            memory_archive_source(path.to_str().unwrap(), &EngineOptions::default()),
            &entries,
            &EngineOptions::default(),
            &JobControl::new()
        )
        .unwrap()
        .is_none());
        entries[0].size = 0;
        let mut bytes = fs::read(&path).unwrap();
        bytes[30] ^= 1;
        fs::write(&path, bytes).unwrap();
        assert!(decode_memory_zip(
            memory_archive_source(path.to_str().unwrap(), &EngineOptions::default()),
            &entries,
            &EngineOptions::default(),
            &JobControl::new()
        )
        .unwrap()
        .is_none());
        let ctl = JobControl::new();
        ctl.cancel();
        assert!(decode_memory_zip(
            memory_archive_source(path.to_str().unwrap(), &EngineOptions::default()),
            &entries,
            &EngineOptions::default(),
            &ctl
        )
        .unwrap_err()
        .contains("cancelled"));
    }
    #[cfg(windows)]
    #[test]
    fn bounded_zip_source_lock_denies_write_delete_until_decoding_finishes() {
        let (_temp, path, _entries) = memory_zip_fixture();
        let lock =
            memory_archive_source(path.to_str().unwrap(), &EngineOptions::default()).unwrap();
        assert!(fs::OpenOptions::new().write(true).open(&path).is_err());
        assert!(fs::rename(&path, path.with_extension("moved")).is_err());
        drop(lock);
        assert!(fs::OpenOptions::new().write(true).open(&path).is_ok());
    }

    #[cfg(all(windows, target_pointer_width = "64"))]
    #[test]
    fn handle_publication_is_atomic_keeps_inherited_acl_and_matches_original_attributes() {
        use std::io::Write;
        use std::os::windows::fs::MetadataExt;
        fn dacl(path: &Path) -> Vec<u8> {
            use std::os::windows::ffi::OsStrExt;
            #[link(name = "Advapi32")]
            extern "system" {
                fn GetFileSecurityW(
                    path: *const u16,
                    info: u32,
                    buffer: *mut u8,
                    length: u32,
                    needed: *mut u32,
                ) -> i32;
            }
            let path = path
                .as_os_str()
                .encode_wide()
                .chain(Some(0))
                .collect::<Vec<_>>();
            let mut size = 0;
            unsafe {
                GetFileSecurityW(path.as_ptr(), 4, std::ptr::null_mut(), 0, &mut size);
            }
            assert!(size > 0);
            let mut result = vec![0; size as usize];
            assert_ne!(
                unsafe { GetFileSecurityW(path.as_ptr(), 4, result.as_mut_ptr(), size, &mut size) },
                0
            );
            result
        }
        let temp = tempfile::tempdir().unwrap();
        let mut guards = CheckedDirectories::default();
        guards.check(temp.path()).unwrap();
        guards.allow_publication(temp.path()).unwrap();
        let oldpath = temp.path().join("old.txt");
        let old = tempfile::NamedTempFile::new_in(temp.path())
            .unwrap()
            .persist(&oldpath)
            .unwrap();
        for name in ["short.txt", "中文😀文件.txt", "odd-name-length.bin"] {
            let path = temp.path().join(name);
            let mut output = output_temp(temp.path(), &guards).unwrap();
            let scratch = output.path().to_path_buf();
            output.write_all(b"verified").unwrap();
            let file = publish_output(&mut output, &path, false).unwrap();
            assert!(!scratch.exists());
            assert_eq!(fs::read(&path).unwrap(), b"verified");
            assert_eq!(
                file.metadata().unwrap().file_attributes(),
                old.metadata().unwrap().file_attributes()
            );
            assert_eq!(dacl(&path), dacl(&oldpath));
            let mut collision = output_temp(temp.path(), &guards).unwrap();
            let scratch = collision.path().to_path_buf();
            collision.write_all(b"must-not-replace").unwrap();
            assert!(publish_output(&mut collision, &path, false).is_err());
            collision.abort().unwrap();
            drop(collision);
            assert!(!scratch.exists());
            assert_eq!(fs::read(&path).unwrap(), b"verified");
            drop(file);
        }
        let target = temp.path().join("readonly.txt");
        fs::write(&target, b"preserve").unwrap();
        let mut perm = fs::metadata(&target).unwrap().permissions();
        perm.set_readonly(true);
        fs::set_permissions(&target, perm).unwrap();
        // A read-only file is kept unless overwrite was chosen; then it is replaced like 7-Zip -aoa.
        assert!(publish_output(&mut output_temp(temp.path(), &guards).unwrap(), &target, false).is_err());
        assert_eq!(fs::read(&target).unwrap(), b"preserve");
        let mut replacement = output_temp(temp.path(), &guards).unwrap();
        replacement.write_all(b"replaced").unwrap();
        drop(publish_output(&mut replacement, &target, true).unwrap());
        assert_eq!(fs::read(&target).unwrap(), b"replaced");
        let newpath = temp.path().join("metadata.txt");
        let published = publish_output(&mut output_temp(temp.path(), &guards).unwrap(), &newpath, false).unwrap();
        let entry = Entry { created: String::new(), accessed: String::new(),
            size_known: true,
            name: "metadata.txt".into(),
            size: 0,
            packed_size: 0,
            is_dir: false,
            crc: String::new(),
            encrypted: false,
            modified: "2020-01-02 03:04:05".into(),
            method: String::new(),
            comment: String::new(),
            attributes: "R".into(),
        };
        restore_metadata(&oldpath, &entry).unwrap();
        restore_open_file_metadata(&published, &entry).unwrap();
        assert_eq!(
            fs::metadata(&oldpath).unwrap().modified().unwrap(),
            fs::metadata(&newpath).unwrap().modified().unwrap()
        );
        assert_eq!(
            fs::metadata(&oldpath).unwrap().file_attributes(),
            fs::metadata(&newpath).unwrap().file_attributes()
        );
        for path in [&oldpath, &newpath] {
            let mut permissions = fs::metadata(path).unwrap().permissions();
            permissions.set_readonly(false);
            fs::set_permissions(path, permissions).unwrap();
        }
    }
    #[test]
    fn bounded_zip_unknown_extra_subfields_are_not_fast_path_eligible() {
        let mut ntfs = vec![0x0a, 0, 32, 0];
        ntfs.extend([0u8; 32]);
        ntfs[8] = 1;
        ntfs[10] = 24;
        assert!(ordinary_zip_extra(&ntfs));
        ntfs[8] = 2;
        assert!(!ordinary_zip_extra(&ntfs));
        assert!(ordinary_zip_extra(&[0x55, 0x54, 5, 0, 1, 0, 0, 0, 0]));
        assert!(!ordinary_zip_extra(&[0x55, 0x54, 5, 0, 7, 0, 0, 0, 0]));
        assert!(!ordinary_zip_extra(&[0x75, 0x78, 5, 0, 2, 1, 0, 1, 0]));
    }
    #[cfg(windows)]
    fn old_no_links(path: &Path) -> Result<(), String> {
        use std::os::windows::fs::MetadataExt;
        for p in path.ancestors() {
            match fs::symlink_metadata(p) {
                Ok(m) if m.file_type().is_symlink() || m.file_attributes() & 0x400 != 0 => {
                    return Err(format!("linked output path rejected: {}", p.display()));
                }
                Ok(_) => {}
                Err(e) if e.kind() == std::io::ErrorKind::NotFound => {}
                Err(e) => return Err(e.to_string()),
            }
        }
        Ok(())
    }
    #[cfg(windows)]
    #[test]
    fn claimed_suffix_pins_owned_directories_and_preserves_foreign_siblings() {
        let temp = tempfile::tempdir().unwrap();
        let root = temp.path().join("claimed");
        let mut guards = CheckedDirectories::default();
        guards.check(temp.path()).unwrap();
        let created = crate::private_stage::create_journal_directory(
            &guards.held[temp.path()].0, root.file_name().unwrap(),
        ).unwrap();
        let proof = created_directories::Identity::owned(&created).unwrap();
        guards.record_created_output_dir(&root, &created, proof).unwrap();
        guards.exclusive_claim = true;
        guards.selected_output_root = Some(root.clone());
        guards.check(&root).unwrap();
        guards.allow_publication(&root).unwrap();
        assert!(guards.held[&root].1);

        let first = root.join("first");
        let second = first.join("second");
        guards.create_dirs(&second).unwrap();
        for path in [&first, &second] {
            let (pin, weak) = &guards.held[path];
            assert!(!weak);
            let index = guards.directory_receipts[&directory_identity(pin).unwrap()];
            assert_eq!(&guards.created_output_dirs[index].0, path);
        }
        let foreign = root.join("foreign");
        fs::create_dir(&foreign).unwrap();
        assert!(guards.create_dirs(&foreign.join("child")).is_err());
        assert_eq!(guards.created_output_dirs.len(), 3);
        drop(guards);
        assert!(!first.exists());
        assert!(foreign.is_dir());
        assert!(!foreign.join("child").exists());
    }

    #[cfg(windows)]
    #[test]
    fn strong_parent_index_tracks_new_aliases_and_live_pin_changes() {
        // Synthetic spellings and ordinary temp handles isolate the index
        // from filesystem case rules. Only the observed identity is relevant.
        let first = tempfile::tempfile().unwrap();
        let second = tempfile::tempfile().unwrap();
        let a = PathBuf::from("parent/A");
        let b = PathBuf::from("parent/a");
        let mut guards = CheckedDirectories::default();
        guards.hold_directory(a.clone(), first.try_clone().unwrap(), false);
        assert!(guards.strong_aliases.is_none());
        assert_eq!(guards.strong_parent_aliases(&b).unwrap(),
            vec![(a.clone(), directory_identity(&first).unwrap())]);

        guards.hold_directory(b.clone(), second.try_clone().unwrap(), false);
        assert_eq!(guards.strong_parent_aliases(&a).unwrap().len(), 2);
        guards.hold_directory(a.clone(), first.try_clone().unwrap(), true);
        assert_eq!(guards.strong_parent_aliases(&a).unwrap(),
            vec![(b.clone(), directory_identity(&second).unwrap())]);
        guards.hold_directory(b.clone(), first.try_clone().unwrap(), false);
        assert_eq!(guards.strong_parent_aliases(&a).unwrap(),
            vec![(b.clone(), directory_identity(&first).unwrap())]);
        guards.hold_directory(b, first, true);
        assert!(guards.strong_parent_aliases(&a).unwrap().is_empty());
    }

    #[cfg(windows)]
    #[test]
    fn checked_directories_pin_ancestors_and_allow_child_publication() {
        use std::os::windows::fs::OpenOptionsExt;
        let t = tempfile::tempdir().unwrap();
        let parent = t.path().join("parent");
        let child = parent.join("child");
        fs::create_dir_all(&child).unwrap();
        let mut guard = CheckedDirectories::default();
        guard.check(&child.join("not-yet-created")).unwrap();
        assert!(guard.pinned(&parent));
        assert!(guard.pinned(&child));
        assert!(fs::rename(&parent, t.path().join("replaced")).is_err());
        assert!(fs::rename(&child, parent.join("replaced")).is_err());
        let mut temp = tempfile::NamedTempFile::new_in(&child).unwrap();
        std::io::Write::write_all(&mut temp, b"published").unwrap();
        guard.allow_publication(&child).unwrap();
        temp.persist_noclobber(child.join("published.txt")).unwrap();
        fs::write(child.join("ordinary.txt"), b"child creation still works").unwrap();
        drop(guard);
        let writer = fs::OpenOptions::new()
            .access_mode(0x40000000)
            .share_mode(7)
            .custom_flags(0x02200000)
            .open(&child)
            .unwrap();
        drop(writer);
        fs::rename(&parent, t.path().join("replaced")).unwrap();
    }
    #[cfg(windows)]
    #[test]
    fn checked_directories_failed_lock_never_caches_and_rechecks_replacement() {
        use std::os::windows::fs::OpenOptionsExt;
        let t = tempfile::tempdir().unwrap();
        let dir = t.path().join("replaceable");
        let other = t.path().join("other");
        fs::create_dir(&dir).unwrap();
        fs::create_dir(&other).unwrap();
        let writer = fs::OpenOptions::new()
            .access_mode(0x40000000)
            .share_mode(2)
            .custom_flags(0x02200000)
            .open(&dir)
            .unwrap();
        let mut guard = CheckedDirectories::default();
        guard.check(&dir).unwrap();
        assert!(!guard.pinned(&dir));
        drop(writer);
        guard.allow_publication(t.path()).unwrap();
        fs::rename(&dir, t.path().join("old")).unwrap();
        let result = Command::new("cmd")
            .args(["/C", "mklink", "/J"])
            .arg(&dir)
            .arg(&other)
            .output()
            .unwrap();
        assert!(result.status.success());
        assert!(guard.check(&dir.join("missing").join("child")).is_err());
        fs::remove_dir(&dir).unwrap();
    }
    #[cfg(windows)]
    #[test]
    fn checked_directory_handle_rechecks_in_place_reparse_change() {
        use std::os::windows::{ffi::OsStrExt, fs::OpenOptionsExt, io::AsRawHandle};
        #[link(name = "Kernel32")]
        extern "system" {
            fn DeviceIoControl(
                handle: *mut std::ffi::c_void,
                code: u32,
                input: *const u8,
                input_size: u32,
                output: *mut u8,
                output_size: u32,
                returned: *mut u32,
                overlapped: *mut std::ffi::c_void,
            ) -> i32;
        }
        let t = tempfile::tempdir().unwrap();
        let dir = t.path().join("checked");
        let target = t.path().join("target");
        fs::create_dir(&dir).unwrap();
        fs::create_dir(&target).unwrap();
        let mut guard = CheckedDirectories::owned_root(&dir);
        guard.check(&dir).unwrap();
        assert!(guard.pinned(&dir));
        let target = fs::canonicalize(target).unwrap();
        let printable = target
            .to_string_lossy()
            .trim_start_matches(r"\\?\")
            .to_owned();
        let substitute = format!(r"\??\{printable}")
            .encode_utf16()
            .collect::<Vec<_>>();
        let printed = std::ffi::OsStr::new(&printable)
            .encode_wide()
            .collect::<Vec<_>>();
        let sublen = (substitute.len() * 2) as u16;
        let printlen = (printed.len() * 2) as u16;
        let mut data = Vec::new();
        data.extend(0xA0000003u32.to_le_bytes());
        data.extend((8 + sublen + 2 + printlen + 2).to_le_bytes());
        data.extend(0u16.to_le_bytes());
        for v in [0u16, sublen, sublen + 2, printlen] {
            data.extend(v.to_le_bytes());
        }
        for v in substitute
            .into_iter()
            .chain(Some(0))
            .chain(printed)
            .chain(Some(0))
        {
            data.extend(v.to_le_bytes());
        }
        assert!(
            fs::OpenOptions::new()
                .access_mode(0x40000000)
                .share_mode(7)
                .custom_flags(0x02200000)
                .open(&dir)
                .is_err(),
            "strong directory must reject reparse write handle"
        );
        guard.allow_publication(&dir).unwrap();
        // Even an explicitly authorized private root loses relative-read
        // eligibility when its direct directory pin permits writes.
        guard.private_stages.insert(dir.clone());
        assert!(guard.private_metadata_parent(&dir).is_none());
        let writer = fs::OpenOptions::new()
            .access_mode(0x40000000)
            .share_mode(7)
            .custom_flags(0x02200000)
            .open(&dir)
            .unwrap();
        let mut returned = 0;
        let ok = unsafe {
            DeviceIoControl(
                writer.as_raw_handle(),
                0x000900A4,
                data.as_ptr(),
                data.len() as u32,
                std::ptr::null_mut(),
                0,
                &mut returned,
                std::ptr::null_mut(),
            )
        };
        assert_ne!(
            ok,
            0,
            "junction insertion: {}",
            std::io::Error::last_os_error()
        );
        drop(writer);
        assert!(checked_staged_metadata_with_relative(&dir.join("missing"), &mut guard, true).is_err());
        assert!(
            guard.check(&dir.join("missing")).is_err(),
            "held metadata must be re-read"
        );
        drop(guard);
        fs::remove_dir(dir).unwrap();
    }
    #[test]
    fn published_handle_restores_same_timestamp_and_readonly_as_path() {
        let t = tempfile::tempdir().unwrap();
        let mut entries = parse_listing(
            b"Path = file\nSize = 3\nModified = 2021-02-03 04:05:06.125\nAttributes = R\n\n",
        )
        .unwrap();
        let entry = entries.remove(0);
        let original = t.path().join("path-metadata");
        fs::write(&original, b"abc").unwrap();
        restore_metadata(&original, &entry).unwrap();
        let target = t.path().join("handle-metadata");
        let mut temp = tempfile::NamedTempFile::new_in(t.path()).unwrap();
        std::io::Write::write_all(&mut temp, b"abc").unwrap();
        let file = temp.persist_noclobber(&target).unwrap();
        restore_open_file_metadata(&file, &entry).unwrap();
        let a = fs::metadata(&original).unwrap();
        let b = file.metadata().unwrap();
        assert_eq!(a.modified().unwrap(), b.modified().unwrap());
        assert!(b.permissions().readonly());
        assert_eq!(fs::read(&target).unwrap(), b"abc");
        drop(file);
        for path in [&original, &target] {
            let mut permissions = fs::metadata(path).unwrap().permissions();
            permissions.set_readonly(false);
            fs::set_permissions(path, permissions).unwrap();
        }
    }
    #[cfg(windows)]
    #[test]
    fn shared_ancestor_checks_do_not_block_unrelated_temporary_publication() {
        let common = tempfile::tempdir().unwrap();
        let mut guard = CheckedDirectories::default();
        guard
            .create_dirs(&common.path().join("owned-output/child"))
            .unwrap();
        assert!(guard.pinned(common.path()));
        let temporary = tempfile::NamedTempFile::new_in(common.path()).unwrap();
        temporary
            .persist_noclobber(common.path().join("unrelated-sibling.txt"))
            .unwrap();
        assert!(common.path().join("unrelated-sibling.txt").is_file());
    }
    fn parallel_fixture(count: usize, bytes: usize) -> (tempfile::TempDir, Vec<Entry>) {
        let stage = tempfile::tempdir().unwrap();
        let mut listing = String::new();
        for i in 0..count {
            let name = format!("file-{i:04}.bin");
            fs::write(stage.path().join(&name), vec![(i % 251) as u8; bytes]).unwrap();
            listing.push_str(&format!(
                "Path = {name}\nSize = {bytes}\nModified = 2020-01-02 03:04:05\n\n"
            ));
        }
        let entries = parse_listing(listing.as_bytes()).unwrap();
        (stage, entries)
    }
    #[test]
    fn parallel_publication_writes_verified_bytes_and_no_temporary_files() {
        let (stage, entries) = parallel_fixture(160, 8193);
        let dest = tempfile::tempdir().unwrap();
        let expected = expected_tree(&entries).unwrap();
        verify_stage(stage.path(), &expected, &JobControl::new()).unwrap();
        let refs = entries.iter().collect::<Vec<_>>();
        let mut guards = CheckedDirectories::default();
        assert_eq!(
            publish_small_files_parallel(
                &refs,
                dest.path(),
                stage.path(),
                &JobControl::new(),
                &mut guards
            )
            .unwrap(),
            160
        );
        for (i, entry) in entries.iter().enumerate() {
            assert_eq!(
                fs::read(dest.path().join(&entry.name)).unwrap_or_else(|e| panic!(
                    "{}: {} ; present {:?}",
                    dest.path().join(&entry.name).display(),
                    e,
                    fs::read_dir(dest.path())
                        .unwrap()
                        .map(|e| e.unwrap().file_name())
                        .collect::<Vec<_>>()
                )),
                vec![(i % 251) as u8; 8193]
            );
        }
        assert_eq!(fs::read_dir(dest.path()).unwrap().count(), 160);
    }
    #[test]
    fn parallel_publication_stops_and_joins_after_collision_and_worker_error() {
        let (stage, entries) = parallel_fixture(160, 8193);
        let refs = entries.iter().collect::<Vec<_>>();
        let dest = tempfile::tempdir().unwrap();
        fs::write(dest.path().join(&entries[0].name), b"keep original").unwrap();
        let mut guards = CheckedDirectories::default();
        assert!(publish_small_files_parallel(
            &refs,
            dest.path(),
            stage.path(),
            &JobControl::new(),
            &mut guards
        )
        .is_err());
        assert_eq!(
            fs::read(dest.path().join(&entries[0].name)).unwrap(),
            b"keep original"
        );
        let files = fs::read_dir(dest.path())
            .unwrap()
            .map(|e| e.unwrap().file_name())
            .collect::<Vec<_>>();
        assert!(files.len() < 160);
        assert!(files
            .iter()
            .all(|f| f.to_string_lossy().starts_with("file-")));
        let failed = tempfile::tempdir().unwrap();
        fs::remove_file(stage.path().join(&entries[0].name)).unwrap();
        assert!(publish_small_files_parallel(
            &refs,
            failed.path(),
            stage.path(),
            &JobControl::new(),
            &mut guards
        )
        .is_err());
        let count = fs::read_dir(failed.path()).unwrap().count();
        assert!(count < 160);
        std::thread::sleep(Duration::from_millis(20));
        assert_eq!(fs::read_dir(failed.path()).unwrap().count(), count);
        assert!(fs::read_dir(failed.path()).unwrap().all(|e| e
            .unwrap()
            .file_name()
            .to_string_lossy()
            .starts_with("file-")));
    }
    #[test]
    fn parallel_publication_running_cancel_waits_for_all_workers() {
        let (stage, entries) = parallel_fixture(512, 64 * 1024);
        let refs = entries.iter().collect::<Vec<_>>();
        let dest = tempfile::tempdir().unwrap();
        let ctl = JobControl::new();
        let done = AtomicBool::new(false);
        let mut guards = CheckedDirectories::default();
        let result = std::thread::scope(|scope| {
            scope.spawn(|| {
                while !done.load(Ordering::Acquire) {
                    if ctl.snapshot().phase == "extracting" {
                        ctl.cancel();
                        break;
                    }
                    std::thread::yield_now();
                }
            });
            let result =
                publish_small_files_parallel(&refs, dest.path(), stage.path(), &ctl, &mut guards);
            done.store(true, Ordering::Release);
            result
        });
        assert!(result.unwrap_err().contains("cancelled"));
        let count = fs::read_dir(dest.path()).unwrap().count();
        assert!(count > 0 && count < 512);
        std::thread::sleep(Duration::from_millis(20));
        assert_eq!(fs::read_dir(dest.path()).unwrap().count(), count);
        assert!(fs::read_dir(dest.path()).unwrap().all(|e| e
            .unwrap()
            .file_name()
            .to_string_lossy()
            .starts_with("file-")));
    }
    #[cfg(windows)]
    #[test]
    fn parallel_publication_rejects_output_junction_without_external_writes() {
        let (stage, mut entries) = parallel_fixture(16, 10);
        let dest = tempfile::tempdir().unwrap();
        let external = tempfile::tempdir().unwrap();
        for entry in &mut entries {
            entry.name = format!("linked/{}", entry.name);
        }
        let link = dest.path().join("linked");
        let result = Command::new("cmd")
            .args(["/C", "mklink", "/J"])
            .arg(&link)
            .arg(external.path())
            .output()
            .unwrap();
        assert!(result.status.success());
        let refs = entries.iter().collect::<Vec<_>>();
        let mut guards = CheckedDirectories::default();
        assert!(publish_small_files_parallel(
            &refs,
            dest.path(),
            stage.path(),
            &JobControl::new(),
            &mut guards
        )
        .is_err());
        assert_eq!(fs::read_dir(external.path()).unwrap().count(), 0);
        drop(guards);
        fs::remove_dir(link).unwrap();
    }
    #[cfg(windows)]
    #[test]
    fn parallel_publication_handles_case_alias_directory_names() {
        let (stage, mut entries) = parallel_fixture(128, 10);
        fs::create_dir(stage.path().join("Dir")).unwrap();
        for entry in &mut entries {
            fs::rename(
                stage.path().join(&entry.name),
                stage.path().join("Dir").join(&entry.name),
            )
            .unwrap();
            entry.name = format!("dir/{}", entry.name);
        }
        let mut directory = parse_listing(b"Path = Dir\nSize = 0\nFolder = +\n\n").unwrap();
        entries.insert(0, directory.remove(0));
        let expected = expected_tree(&entries).unwrap();
        verify_stage(stage.path(), &expected, &JobControl::new()).unwrap();
        let dest = tempfile::tempdir().unwrap();
        let refs = entries.iter().collect::<Vec<_>>();
        let mut guard = CheckedDirectories::default();
        assert_eq!(
            publish_small_files_parallel(
                &refs,
                dest.path(),
                stage.path(),
                &JobControl::new(),
                &mut guard
            )
            .unwrap(),
            128
        );
        assert_eq!(fs::read_dir(dest.path().join("Dir")).unwrap().count(), 128);
    }
    #[cfg(windows)]
    #[test]
    fn attribute_fastpath_is_limited_to_unambiguous_disk_paths() {
        assert!(attribute_query_path(Path::new(r"C:\plain\file.txt")).is_some());
        assert!(attribute_query_path(Path::new(r"\\?\C:\plain\file.txt")).is_some());
        for path in [
            r"relative\file",
            r"C:relative",
            r"\rooted",
            r"\\server\share\file",
            r"\\?\UNC\server\share\file",
            r"\\.\PhysicalDrive0",
            r"C:\a\..\file",
            r"C:\a\file.",
            r"C:\a\file:stream",
            r"C:\NUL",
            r"C:/plain/file",
        ] {
            assert!(attribute_query_path(Path::new(path)).is_none(), "{path}");
            assert!(unambiguous_disk_path(Path::new(path)).is_none(), "{path}");
        }
        let long = format!("C:\\{}\\file", "long\\".repeat(60));
        assert!(attribute_query_path(Path::new(&long)).is_none());
        assert!(unambiguous_disk_path(Path::new(&long)).is_some());
        assert!(attribute_query_path(Path::new(&format!(r"\\?\{long}"))).is_some());
    }
    #[cfg(windows)]
    #[test]
    fn attribute_fastpath_matches_metadata_on_controlled_fixtures() {
        let t = tempfile::tempdir().unwrap();
        let dir = t.path().join("ordinary");
        fs::create_dir(&dir).unwrap();
        let file = dir.join("file.txt");
        fs::write(&file, b"fixture").unwrap();
        let missing = dir.join("missing").join("leaf");
        assert_eq!(fast_reparse_attribute(&missing), None);
        for path in [&dir, &file, &missing] {
            assert_eq!(no_links(path), old_no_links(path));
        }
        let mut deep = dir.clone();
        for _ in 0..35 {
            deep.push("deep-folder");
        }
        fs::create_dir_all(&deep).unwrap();
        // Ordinary long paths fall back; std alone supplies their normalization.
        let ordinary = PathBuf::from(deep.to_string_lossy().trim_start_matches(r"\\?\"));
        assert!(attribute_query_path(&ordinary).is_none());
        assert_eq!(no_links(&ordinary), old_no_links(&ordinary));
        let verbatim = fs::canonicalize(&deep).unwrap();
        assert_eq!(fast_reparse_attribute(&verbatim), Some(false));
        assert_eq!(no_links(&verbatim), old_no_links(&verbatim));
    }
    #[cfg(windows)]
    #[test]
    fn attribute_fastpath_rejects_junction_at_every_ancestor_depth() {
        let t = tempfile::tempdir().unwrap();
        let target = t.path().join("target");
        let link = t.path().join("junction");
        fs::create_dir(&target).unwrap();
        let result = std::process::Command::new("cmd")
            .args(["/C", "mklink", "/J"])
            .arg(&link)
            .arg(&target)
            .output()
            .unwrap();
        assert!(
            result.status.success(),
            "junction fixture failed: {}",
            String::from_utf8_lossy(&result.stderr)
        );
        assert_eq!(fast_reparse_attribute(&link), Some(true));
        let mut path = link.clone();
        for _ in 0..8 {
            let new = no_links(&path);
            assert!(new
                .as_ref()
                .unwrap_err()
                .contains("linked output path rejected"));
            assert_eq!(new, old_no_links(&path));
            path.push("missing-child");
        }
        fs::remove_dir(&link).unwrap();
        assert!(target.is_dir());
    }
    #[test]
    fn normalized_aliases_and_file_parent_conflicts_are_rejected() {
        assert!(parse_listing(b"Path = ./a\nSize = 1\n\nPath = a\nSize = 1\n\n").is_err());
        for bytes in [
            b"Path = a\nSize = 1\n\nPath = a/b\nSize = 1\n\n".as_slice(),
            b"Path = a/b\nSize = 1\n\nPath = a\nSize = 1\n\n".as_slice(),
        ] {
            assert!(expected_tree(&parse_listing(bytes).unwrap()).is_err());
        }
    }
    #[test]
    fn staging_tree_must_match_manifest_before_publication() {
        let entries = parse_listing(b"Path = dir/file\nSize = 3\n\n").unwrap();
        let expected = expected_tree(&entries).unwrap();
        let t = tempfile::tempdir().unwrap();
        fs::create_dir(t.path().join("dir")).unwrap();
        fs::write(t.path().join("dir/file"), b"abc").unwrap();
        verify_stage(t.path(), &expected, &JobControl::new()).unwrap();
        fs::write(t.path().join("surprise"), b"abc").unwrap();
        assert!(verify_stage(t.path(), &expected, &JobControl::new()).is_err());
        fs::remove_file(t.path().join("surprise")).unwrap();
        fs::write(t.path().join("dir/file"), b"shortened or enlarged").unwrap();
        assert!(verify_stage(t.path(), &expected, &JobControl::new()).is_err());
    }
}

#[cfg(test)]
mod update_modes_tests;
