//! Deep extraction owns a private recovery tree and never removes original inputs.
//! Known-size archive limits are conservative preflight and verified-output checks;
//! raw streams additionally have an enforced stdout write bound.
use super::*;
use crate::deep_extract_plan::{Candidate, Limits, Plan, State};
use serde::{Deserialize, Serialize};
use std::collections::BTreeSet;

mod discovery;

#[derive(Clone, Deserialize, Serialize)]
#[serde(default, deny_unknown_fields)]
pub struct Settings {
    pub depth: usize,
    pub archives: usize,
    pub files: u64,
    pub bytes: u64,
    pub reserve_bytes: u64,
    pub recovery_directory: Option<String>,
    pub dedicated_output: bool,
}
impl Default for Settings {
    fn default() -> Self {
        let v = Limits::default();
        Self {
            depth: v.depth,
            archives: v.archives,
            files: v.files,
            bytes: v.bytes,
            reserve_bytes: v.reserve_bytes,
            recovery_directory: None,
            dedicated_output: false,
        }
    }
}
impl From<Settings> for Limits {
    fn from(s: Settings) -> Self {
        Self {
            depth: s.depth,
            archives: s.archives,
            files: s.files,
            bytes: s.bytes,
            reserve_bytes: s.reserve_bytes,
        }
    }
}
#[derive(Clone, Debug)]
enum Kind {
    Archive,
    Stream(&'static str),
    Invalid(String),
    MissingFirst(String),
}
#[derive(Clone)]
struct Source {
    path: PathBuf,
    parts: Vec<PathBuf>,
    kind: Kind,
}
struct VerifiedVolume {
    path: PathBuf,
    identity: (u32, u64),
    length: u64,
    modified: std::time::SystemTime,
}
impl VerifiedVolume {
    fn read(path: PathBuf, file: &File) -> Option<Self> {
        let metadata = file.metadata().ok()?;
        Some(Self {
            path,
            identity: directory_identity(file).ok()?,
            length: metadata.len(),
            modified: metadata.modified().ok()?,
        })
    }
    fn unchanged(&self) -> bool {
        crate::engine_stream::open_source_leaf(&self.path)
            .ok()
            .and_then(|file| Self::read(self.path.clone(), &file))
            .is_some_and(|current| {
                (current.identity, current.length, current.modified)
                    == (self.identity, self.length, self.modified)
            })
    }
}
#[derive(Serialize)]
pub struct Pending {
    pub node: usize,
    pub name: String,
    pub source: String,
    pub ancestry: Vec<String>,
    pub reason: String,
}
#[derive(Serialize)]
pub struct Report {
    pub destination: String,
    pub outputs: Vec<String>,
    pub files: usize,
    pub partial: bool,
    pub pending: Vec<Pending>,
    pub recovery_path: Option<String>,
    pub decoded_bytes: u64,
    pub decoded_files: u64,
    pub archives: usize,
    pub max_depth: usize,
    pub summary: String,
    pub retained_archives: Vec<String>,
    /// Sorted zero-based positions in retained_archives. A path may itself
    /// contain our display separator, so consumers must not split it.
    pub retained_root_indices: Vec<usize>,
    pub undiscovered_sources: u64,
    pub publish_error: Option<String>,
    pub finished: bool,
    pub accounted_bytes: u64,
    pub verified_output_bytes: u64,
    pub accounting_estimated: bool,
    pub protected_archives: Vec<String>,
    pub retained_matching_files: Vec<String>,
}
pub struct Session {
    stage: Option<ShellDragDirectory>,
    pause_snapshot: Option<String>,
    plan: Plan,
    sources: HashMap<String, Source>,
    options: EngineOptions,
    dest: Option<PathBuf>,
    smart: bool,
    dedicated_output: bool,
    assigned_targets: HashMap<usize, PathBuf>,
    outputs: Vec<String>,
    published: BTreeSet<usize>,
    published_files: BTreeSet<usize>,
    supplied_inputs: Vec<PathBuf>,
    root_inputs: HashSet<PathBuf>,
    attached: BTreeSet<usize>,
    finished: bool,
    publish_error: Option<String>,
    serial: usize,
    // At most one supplied credential per approved node. Roots are the
    // explicit initial selection. A child requires its own manual resume.
    supplied: HashMap<usize, (String, bool)>,
    root_passwords: HashMap<usize, String>,
    used_passwords: Vec<(String, String)>,
    deferred: discovery::Deferred,
    verified_bytes: u64,
    estimated: bool,
    publication: file_workspace::DeepPublicationLedger,
    retained_matching_files: BTreeSet<String>,
    verified_split_parts: HashMap<usize, Vec<VerifiedVolume>>,
}
impl Drop for Session {
    fn drop(&mut self) {
        // A partially decoded/published session is deliberately recoverable after app exit.
        if !self.finished {
            if let Some(stage) = self.stage.as_ref() {
                stage.retain_for_shell();
            }
        } else if self.pause_snapshot.is_some() {
            if let Some(stage) = self.stage.take() {
                let path = stage.path().to_owned();
                drop(stage);
                super::recovery_files::retire_missing(&path);
            }
        }
        self.options.password = None;
        self.supplied.clear();
        self.root_passwords.clear();
    }
}
fn string(path: &Path) -> Result<String, String> {
    path.to_str()
        .map(str::to_owned)
        .ok_or_else(|| "路径不是有效 Unicode".into())
}
fn source_key(path: &Path) -> String {
    File::open(path)
        .ok()
        .and_then(|f| directory_identity(&f).ok())
        .map(|(volume, id)| format!("{volume}:{id}"))
        .unwrap_or_else(|| path.to_string_lossy().into_owned())
}
fn ordinary_name(path: &Path) -> String {
    path.file_name()
        .unwrap_or_default()
        .to_string_lossy()
        .into_owned()
}
fn application_extension(path: &Path) -> bool {
    path.extension().and_then(|e| e.to_str()).is_some_and(|e| {
        [
            "docx",
            "docm",
            "dotx",
            "dotm",
            "xlsx",
            "xlsm",
            "xltx",
            "xltm",
            "pptx",
            "pptm",
            "potx",
            "potm",
            "ppsx",
            "ppsm",
            "vsdx",
            "vsdm",
            "vssx",
            "vssm",
            "vstx",
            "vstm",
            "xps",
            "oxps",
            "odt",
            "ods",
            "odp",
            "epub",
            "apk",
            "aab",
            "apks",
            "xapk",
            "jar",
            "war",
            "ear",
            "nupkg",
            "vsix",
            "crx",
            "xpi",
            "ipa",
            "appx",
            "msix",
            "appxbundle",
            "msixbundle",
        ]
        .iter()
        .any(|v| e.eq_ignore_ascii_case(v))
    })
}
fn stream_name(path: &Path) -> Result<String, String> {
    let name = ordinary_name(path);
    let lower = name.to_ascii_lowercase();
    let mapped = if lower.ends_with(".tgz") {
        Some((4, ".tar"))
    } else if lower.ends_with(".tbz2") {
        Some((5, ".tar"))
    } else if lower.ends_with(".txz") || lower.ends_with(".tlz") {
        Some((4, ".tar"))
    } else if lower.ends_with(".tzst") {
        Some((5, ".tar"))
    } else {
        None
    };
    let name = if let Some((n, suffix)) = mapped {
        format!("{}{suffix}", &name[..name.len() - n])
    } else {
        path.file_stem()
            .and_then(|n| n.to_str())
            .unwrap_or("decoded")
            .to_owned()
    };
    validate_name(&name)?;
    Ok(name)
}
fn extension_hint(path: &Path) -> bool {
    let lower = ordinary_name(path).to_ascii_lowercase();
    [
        ".zip", ".7z", ".rar", ".tar", ".gz", ".gzip", ".bz2", ".xz", ".tgz", ".tbz2", ".txz",
        ".zst", ".zstd", ".tzst", ".tar.lzma", ".tlz",
    ]
    .iter()
    .any(|s| lower.ends_with(s))
        || matches!(
            crate::deep_volume_plan::classify(&ordinary_name(path), &[]),
            crate::deep_volume_plan::Member::First { .. }
        )
}
fn signature(header: &[u8]) -> Option<Kind> {
    if header.starts_with(&[0x1f, 0x8b]) {
        return Some(Kind::Stream("gzip"));
    }
    if header.starts_with(b"BZh") {
        return Some(Kind::Stream("bzip2"));
    }
    if header.starts_with(&[0xfd, b'7', b'z', b'X', b'Z', 0]) {
        return Some(Kind::Stream("xz"));
    }
    if header.starts_with(&[0x28, 0xb5, 0x2f, 0xfd]) {
        return Some(Kind::Stream("zstd"));
    }
    if header.starts_with(b"PK\x03\x04")
        || header.starts_with(b"PK\x05\x06")
        || header.starts_with(b"PK\x07\x08")
        || header.starts_with(b"7z\xbc\xaf\x27\x1c")
        || header.starts_with(b"Rar!\x1a\x07")
        || header.get(257..262) == Some(b"ustar")
    {
        return Some(Kind::Archive);
    }
    None
}
fn sniff(path: &Path) -> Result<Option<Kind>, String> {
    let mut file = crate::engine_stream::open_source_leaf(path).map_err(|e| e.to_string())?;
    let mut head = [0u8; 512];
    let n = file.read(&mut head).map_err(|e| e.to_string())?;
    let h = &head[..n];
    if let Some(kind) = signature(h) {
        return Ok(Some(kind));
    }
    // Candidate only: the existing listing/decoder remains the format proof.
    // A bounded tail probe catches prefixed ZIPs; SFX receives a bounded header scan.
    let len = file.metadata().map_err(|e| e.to_string())?.len();
    let tail_len = len.min(65557);
    file.seek(SeekFrom::End(-(tail_len as i64)))
        .map_err(|e| e.to_string())?;
    let mut tail = vec![0; tail_len as usize];
    file.read_exact(&mut tail).map_err(|e| e.to_string())?;
    if tail.windows(4).any(|w| w == b"PK\x05\x06") {
        return Ok(Some(Kind::Archive));
    }
    if h.starts_with(b"MZ") {
        file.rewind().map_err(|e| e.to_string())?;
        let mut prefix = Vec::new();
        file.take(1024 * 1024)
            .read_to_end(&mut prefix)
            .map_err(|e| e.to_string())?;
        if prefix.windows(6).any(|w| w == b"7z\xbc\xaf\x27\x1c")
            || prefix.windows(7).any(|w| w == b"Rar!\x1a\x07")
        {
            return Ok(Some(Kind::Archive));
        }
    }
    // LZMA-alone has no fixed magic. Only a declared TAR.LZMA suffix selects
    // this decoder, whose success and expansion limits are checked as usual.
    if compressed_tar::codec(&ordinary_name(path)) == Some("lzma") {
        return Ok(Some(Kind::Stream("lzma")));
    }
    Ok(extension_hint(path).then_some(Kind::Archive))
}
pub fn application_container(entries: &[Entry]) -> bool {
    let mut content_types = false;
    let mut package_relationships = false;
    let mut office_payload = false;
    let mut android_manifest = false;
    let mut android_payload = false;
    let mut appx_manifest = false;
    let mut appx_blocks = false;
    let mut mimetype = false;
    let mut publication_payload = false;
    for entry in entries {
        let mut components = entry.name.split(['/', '\\']);
        let first = components.next().unwrap_or_default();
        match components.next() {
            None => {
                content_types |= !entry.is_dir && first.eq_ignore_ascii_case("[content_types].xml");
                android_manifest |= first.eq_ignore_ascii_case("androidmanifest.xml");
                android_payload |= first.eq_ignore_ascii_case("classes.dex");
                appx_manifest |= first.eq_ignore_ascii_case("appxmanifest.xml");
                appx_blocks |= first.eq_ignore_ascii_case("appxblockmap.xml");
                mimetype |= first.eq_ignore_ascii_case("mimetype");
                publication_payload |= first.eq_ignore_ascii_case("content.xml");
            }
            Some(second) => {
                office_payload |= ["word", "xl", "ppt", "visio"].iter().any(|dir| first.eq_ignore_ascii_case(dir));
                // OPC root relationships also identify renamed XPS/OXPS and
                // other document packages. Nested parts alone are insufficient.
                package_relationships |= !entry.is_dir
                    && first.eq_ignore_ascii_case("_rels")
                    && second.eq_ignore_ascii_case(".rels")
                    && components.next().is_none();
                android_payload |= first.eq_ignore_ascii_case("res");
                if first.eq_ignore_ascii_case("meta-inf") && components.next().is_none() {
                    if second.eq_ignore_ascii_case("manifest.mf") {
                        return true;
                    }
                    publication_payload |= second.eq_ignore_ascii_case("container.xml");
                }
            }
        }
    }
    (content_types && (office_payload || package_relationships))
        || (android_manifest && android_payload)
        || (appx_manifest && appx_blocks)
        || (mimetype && publication_payload)
}

/// Read only a bounded signature for formats supported by deep extraction.
pub fn home_deep_candidate(path: &Path) -> Result<bool, String> {
    Ok(!application_extension(path) && sniff(path)?.is_some())
}

pub fn home_application_extension(path: &Path) -> bool {
    application_extension(path)
}

/// Keep multi-volume inputs together in the existing deep workflow.
pub fn home_volume_member(path: &Path) -> bool {
    use crate::deep_volume_plan::{classify, Member};
    let name = ordinary_name(path);
    match classify(&name, &[]) {
        Member::First { .. } => true,
        Member::Later { .. } => first_volume(path).is_ok_and(|first| {
            sniff(&first).is_ok_and(|kind| kind.is_some())
        }),
        Member::Ordinary => match path.extension().and_then(|ext| ext.to_str()).map(str::to_ascii_lowercase).as_deref() {
            Some("zip") => path.with_extension("z01").is_file() || path.with_extension("z001").is_file(),
            Some("rar") => path.with_extension("r00").is_file(),
            _ => false,
        },
    }
}

/// Use the browsing listing first. For a small, ordinary ZIP wrapper, look at
/// at most four unencrypted payload prefixes without creating any output.
pub fn home_nested_candidate(path: &Path, entries: &[Entry]) -> bool {
    let mut files = entries.iter().filter(|e| !e.is_dir);
    if files.clone().any(|e| {
        let name = Path::new(&e.name);
        !application_extension(name) && extension_hint(name)
    }) {
        return true;
    }
    if entries.len() > 128
        || !path.extension().is_some_and(|ext| ext.eq_ignore_ascii_case("zip"))
        || files.clone().take(5).count() > 4
        || crate::machine_policy::scope().restricted()
    {
        return false;
    }
    let Ok(mut source) = crate::engine_stream::pin(path) else {
        return false;
    };
    let Ok(Some(index)) = zip_volume_view::single_disk_record(&mut source) else {
        return false;
    };
    if index.zip64 || usize::from(index.entries) != entries.len()
        || index.directory_size > 256 * 1024
        || u64::from(index.directory) + u64::from(index.directory_size) != index.end_record
    {
        return false;
    }
    let Ok(mut zip) = zip::ZipArchive::new(&mut *source) else {
        return false;
    };
    if zip.len() != entries.len() {
        return false;
    }
    files.any(|entry| {
        if entry.encrypted || entry.size < 6
            || !matches!(entry.method.as_str(), "Store" | "Deflate")
            || application_extension(Path::new(&entry.name))
        {
            return false;
        }
        let Some(index) = zip.index_for_name(&entry.name.replace('\\', "/")) else {
            return false;
        };
        let Ok(member) = zip.by_index_raw(index) else {
            return false;
        };
        zip_prefix_has_archive_signature(member)
    })
}

fn zip_prefix_has_archive_signature<R: Read + Seek>(mut member: zip::read::ZipFile<'_, R>) -> bool {
    use miniz_oxide::inflate::{
        core::{decompress, inflate_flags::TINFL_FLAG_USING_NON_WRAPPING_OUTPUT_BUF, DecompressorOxide},
        TINFLStatus,
    };

    if member.encrypted() || member.size() < 6 {
        return false;
    }
    let mut prefix = [0u8; 512];
    let length = member.size().min(prefix.len() as u64) as usize;
    let prefix = &mut prefix[..length];
    match member.compression() {
        zip::CompressionMethod::Stored => {
            if member.read_exact(prefix).is_err() {
                return false;
            }
        }
        zip::CompressionMethod::Deflated => {
            // Read at most 64 KiB of Deflate input even if it emits no prefix.
            // The output buffer stops decompression at the desired prefix.
            let mut packed = vec![0; member.compressed_size().min(64 * 1024) as usize];
            if member.read_exact(&mut packed).is_err() {
                return false;
            }
            let (status, _, written) = decompress(
                &mut DecompressorOxide::new(),
                &packed,
                prefix,
                0,
                TINFL_FLAG_USING_NON_WRAPPING_OUTPUT_BUF,
            );
            if written != length || !matches!(status, TINFLStatus::Done | TINFLStatus::HasMoreOutput) {
                return false;
            }
        }
        _ => return false,
    }
    signature(prefix).is_some()
}

fn family(path: &Path, peers: &[PathBuf]) -> Vec<PathBuf> {
    let siblings = peers
        .iter()
        .filter(|p| p.parent() == path.parent())
        .map(|p| ordinary_name(p))
        .collect::<Vec<_>>();
    let names = crate::deep_volume_plan::content_family(&ordinary_name(path), &siblings);
    peers
        .iter()
        .filter(|p| p.parent() == path.parent() && names.contains(&ordinary_name(p)))
        .cloned()
        .collect()
}

// Recognize a raw 7z byte stream cut into consecutively numbered volumes.
// Never claim an extra file just because it shares a name with the first part.
fn open_exact_numbered_7z(first: &Path, ctl: &JobControl) -> Option<Vec<(PathBuf, File)>> {
    let prefix = first.file_name()?.to_str()?.strip_suffix(".001")?;
    if !Path::new(prefix).extension()?.eq_ignore_ascii_case("7z") {
        return None;
    }
    let mut first_file = crate::engine_stream::open_source_leaf(first).ok()?;
    let mut start = [0u8; 32];
    first_file.read_exact(&mut start).ok()?;
    if !start.starts_with(b"7z\xbc\xaf\x27\x1c")
        || start[6] != 0
        || crc32fast::hash(&start[12..]) != u32::from_le_bytes(start[8..12].try_into().ok()?)
    {
        return None;
    }
    let next_offset = u64::from_le_bytes(start[12..20].try_into().ok()?);
    let next_size = u64::from_le_bytes(start[20..28].try_into().ok()?);
    let end = 32u64.checked_add(next_offset)?.checked_add(next_size)?;
    let mut total = first_file.metadata().ok()?.len();
    if next_size == 0 || total >= end {
        return None;
    }
    let mut parts = vec![(first.to_owned(), first_file)];
    for number in 2..=1024 {
        ctl.check().ok()?;
        let path = first.with_file_name(format!("{prefix}.{number:03}"));
        let file = crate::engine_stream::open_source_leaf(&path).ok()?;
        let length = file.metadata().ok()?.len();
        if length == 0 {
            return None;
        }
        total = total.checked_add(length)?;
        if total > end {
            return None;
        }
        parts.push((path, file));
        if total == end {
            let next = first.with_file_name(format!("{prefix}.{:03}", number + 1));
            return match fs::symlink_metadata(next) {
                Err(error) if error.kind() == std::io::ErrorKind::NotFound => Some(parts),
                _ => None,
            };
        }
    }
    None
}

fn confirmed_numbered_7z(
    parts: &[(PathBuf, File)],
    opts: &EngineOptions,
) -> Option<Vec<VerifiedVolume>> {
    let proof = parts
        .iter()
        .map(|(path, file)| VerifiedVolume::read(path.clone(), file))
        .collect::<Option<Vec<_>>>()?;
    let properties = archive_properties::read(proof.first()?.path.to_str()?, opts).ok()?;
    let [outer, inner] = properties.layers.as_slice() else {
        return None;
    };
    let field = |layer: &archive_properties::Layer, key: &str| layer.fields.get(key).cloned();
    let total = proof
        .iter()
        .try_fold(0u64, |sum, part| sum.checked_add(part.length))?;
    (!properties.partial
        && field(outer, "Type").as_deref() == Some("Split")
        && field(inner, "Type").as_deref() == Some("7z")
        && field(outer, "Volumes").and_then(|n| n.parse::<usize>().ok()) == Some(proof.len())
        && field(outer, "Total Physical Size").and_then(|n| n.parse::<u64>().ok()) == Some(total)
        && field(inner, "Physical Size").and_then(|n| n.parse::<u64>().ok()) == Some(total))
    .then_some(proof)
}
// Existing bounded engine metadata can prove an independently readable file.
// Unknown metadata never authorizes consuming or removing a guessed companion.
fn standalone_archive(path: &Path, opts: &EngineOptions) -> bool {
    let Ok(properties) = archive_properties::read(&path.to_string_lossy(), opts) else {
        return false;
    };
    if properties.partial || properties.layers.len() != 1 {
        return false;
    }
    let fields = &properties.layers[0].fields;
    let kind = fields
        .get("Type")
        .map(|s| s.to_ascii_lowercase())
        .unwrap_or_default();
    if !["zip", "7z", "tar", "gzip", "bzip2", "xz"].contains(&kind.as_str())
        || fields.get("Multivolume").is_some_and(|s| s == "+")
        || fields
            .get("Volumes")
            .is_some_and(|s| s.parse::<u64>().ok() != Some(1))
    {
        return false;
    }
    let size = fs::metadata(path).map(|m| m.len()).unwrap_or(0);
    fields
        .get("Physical Size")
        .and_then(|s| s.parse::<u64>().ok())
        .is_some_and(|n| n > 0 && n <= size)
}
fn add_root_family(
    path: &Path,
    inputs: &mut HashSet<PathBuf>,
    directories: &mut HashMap<PathBuf, Option<Vec<String>>>,
) -> bool {
    use crate::deep_volume_plan::{classify, root_family, Member};
    inputs.insert(path.to_owned());
    let canonical = fs::canonicalize(path).unwrap_or_else(|_| path.to_owned());
    inputs.insert(canonical.clone());
    let Some(parent) = canonical.parent() else {
        return false;
    };
    let name = ordinary_name(&canonical);
    if !matches!(
        canonical
            .extension()
            .and_then(|ext| ext.to_str())
            .map(str::to_ascii_lowercase)
            .as_deref(),
        Some("zip" | "rar" | "exe")
    ) && !crate::deep_volume_plan::first_probe(&name)
        && matches!(classify(&name, &[]), Member::Ordinary)
    {
        return true;
    }
    let siblings = directories.entry(parent.to_owned()).or_insert_with(|| {
        let entries = match fs::read_dir(parent) {
            Ok(entries) => entries,
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => return Some(Vec::new()),
            Err(_) => return None,
        };
        entries
            .map(|entry| entry.map(|entry| entry.file_name().to_string_lossy().into_owned()))
            .collect::<std::io::Result<Vec<_>>>()
            .ok()
    });
    let Some(siblings) = siblings else {
        return false;
    };
    let first = match classify(&name, siblings) {
        Member::Later {
            first: Some(first), ..
        } => first,
        Member::Later { expected, .. } => expected,
        _ => name,
    };
    inputs.insert(parent.join(&first));
    inputs.extend(
        root_family(&first, siblings)
            .into_iter()
            .map(|name| parent.join(name)),
    );
    true
}
fn first_volume(path: &Path) -> Result<PathBuf, String> {
    use crate::deep_volume_plan::{classify, Member};
    let name = ordinary_name(path);
    if !matches!(classify(&name, &[]), Member::Later { .. }) {
        return Ok(path.to_owned());
    }
    let parent = path.parent().ok_or("分卷缺少父目录")?;
    let siblings = fs::read_dir(parent)
        .map_err(|e| e.to_string())?
        .map(|entry| {
            entry
                .map(|entry| entry.file_name().to_string_lossy().into_owned())
                .map_err(|e| e.to_string())
        })
        .collect::<Result<Vec<_>, _>>()?;
    match classify(&name, &siblings) {
        Member::Later {
            first: Some(first), ..
        } => Ok(parent.join(first)),
        Member::Later { expected, .. } => Err(format!(
            "缺少第一卷 {expected}；现有分卷已保留，请定位第一卷后重试或保留此包继续"
        )),
        _ => Ok(path.to_owned()),
    }
}
fn volume_member(path: &Path, peers: &[PathBuf]) -> crate::deep_volume_plan::Member {
    let initial = crate::deep_volume_plan::classify(&ordinary_name(path), &[]);
    if !matches!(initial, crate::deep_volume_plan::Member::Later { .. }) {
        return initial;
    }
    let siblings = peers
        .iter()
        .filter(|p| p.parent() == path.parent())
        .map(|p| ordinary_name(p))
        .collect::<Vec<_>>();
    crate::deep_volume_plan::classify(&ordinary_name(path), &siblings)
}
fn missing_volume_key(path: &Path, family: &str) -> String {
    format!(
        "missing-first:{}:{family}",
        path.parent().unwrap_or(Path::new("")).display()
    )
}

// Use one first-volume, missing-family and file-identity rule in both the
// background review and the authoritative session. Review never decodes data.
fn resolve_root(input: &Path, peers: &[PathBuf]) -> (PathBuf, String, Option<Kind>) {
    match first_volume(input) {
        Ok(path) => {
            let key = source_key(&path);
            (path, key, None)
        }
        Err(error) => {
            let (key, kind) = match volume_member(input, peers) {
                crate::deep_volume_plan::Member::Later { family, expected, .. } => {
                    (missing_volume_key(input, &family), Kind::MissingFirst(expected))
                }
                _ => (source_key(input), Kind::Invalid(error)),
            };
            (input.to_owned(), key, Some(kind))
        }
    }
}

/// Read-only feedback before a batch is admitted. Session::start repeats
/// this check immediately before creation and still handles any IO error.
pub fn review_recovery_base(base: &Path) -> Result<(), String> {
    no_links(base).map_err(|e| format!("无法使用恢复目录，请检查路径。{e}"))?;
    match fs::symlink_metadata(base) {
        Ok(meta) if !meta.is_dir() => {
            Err("恢复目录指向现有文件。请选择文件夹，或输入新文件夹的完整路径。".into())
        }
        Ok(_) => Ok(()),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(()),
        Err(e) => Err(format!("无法读取恢复目录，请检查路径。{e}")),
    }
}

pub fn review_root_limit<'a>(
    inputs: impl Iterator<Item = &'a str>,
    archives: usize,
    ctl: &JobControl,
) -> Result<Option<String>, String> {
    let mut peers = Vec::new();
    for path in inputs {
        ctl.check()?;
        peers.push(absolute(path)?);
    }
    let mut sources = HashSet::new();
    for input in &peers {
        ctl.check()?;
        sources.insert(resolve_root(input, &peers).1);
    }
    ctl.check()?;
    Ok(crate::deep_extract_plan::root_limit_notice(sources.len(), archives))
}

fn measure(path: &Path, ctl: &JobControl) -> Result<(u64, u64), String> {
    ctl.check()?;
    let meta = fs::symlink_metadata(path).map_err(|e| e.to_string())?;
    if meta.file_type().is_symlink() {
        return Err("解码结果包含链接".into());
    }
    if meta.is_file() {
        return Ok((1, meta.len()));
    }
    let mut result = (0u64, 0u64);
    for entry in fs::read_dir(path).map_err(|e| e.to_string())? {
        let (files, bytes) = measure(&entry.map_err(|e| e.to_string())?.path(), ctl)?;
        result.0 = result.0.checked_add(files).ok_or("文件数量溢出")?;
        result.1 = result.1.checked_add(bytes).ok_or("解码量溢出")?;
    }
    Ok(result)
}
impl Session {
    pub fn start(
        inputs: Vec<String>,
        destination: &str,
        smart: bool,
        mut options: EngineOptions,
        settings: Settings,
    ) -> Result<Self, String> {
        let dest = (!destination.trim().is_empty())
            .then(|| absolute(destination))
            .transpose()?;
        let dedicated_output = settings.dedicated_output || dest.is_none();
        let ctl = control(&options);
        ctl.check()?;
        let base = if let Some(path) = settings
            .recovery_directory
            .as_deref()
            .filter(|p| !p.trim().is_empty())
        {
            absolute(path)?
        } else {
            std::env::var_os("LOCALAPPDATA")
                .map(PathBuf::from)
                .ok_or("无法定位恢复文件夹")?
                .join("qing-zip")
                .join("DeepRecovery")
        };
        let peers = inputs
            .iter()
            .map(|p| absolute(p))
            .collect::<Result<Vec<_>, _>>()?;
        let mut root_inputs: HashSet<_> = peers.iter().cloned().collect();
        let mut directories = HashMap::new();
        let mut roots = vec![];
        let mut sources = HashMap::new();
        for input in &peers {
            ctl.check()?;
            let (path, key, issue) = resolve_root(input, &peers);
            let kind = issue.unwrap_or_else(|| match sniff(&path) {
                Ok(Some(kind)) => kind,
                Ok(None) => Kind::Invalid(format!("未识别为支持的压缩包：{}", path.display())),
                Err(error) => Kind::Invalid(error),
            });
            add_root_family(&path, &mut root_inputs, &mut directories);
            roots.push(Candidate {
                source: key.clone(),
                name: ordinary_name(&path),
            });
            sources.insert(
                key,
                Source {
                    parts: vec![path.clone()],
                    path,
                    kind,
                },
            );
        }
        let plan = Plan::new(roots, settings.into())?;
        // Selection applies exclusively to the selected root; child archives are complete.
        if plan.roots.len() > 1 && !options.selected.is_empty() {
            return Err("批量深度解压不支持跨压缩包选定范围".into());
        }
        ctl.check()?;
        review_recovery_base(&base)?;
        fs::create_dir_all(&base).map_err(|e| format!("无法创建恢复目录：{}。{e}", base.display()))?;
        let stage = ShellDragDirectory::create_named_in(&base, "deep-")?;
        options.verification_capture = None;
        options.verification_reuse = None;
        fs::write(stage.path().join("恢复说明.txt"), super::recovery_files::NOTE).map_err(|e| e.to_string())?;
        if let Some(password) = options.password.as_deref() {
            crate::engine_password::validate(password)?;
        }
        let mut supplied = HashMap::new();
        if let Some(password) = options.password.take() {
            let remember = options.extraction_password_use.is_some();
            for &root in &plan.roots {
                supplied.insert(root, (password.clone(), remember));
            }
        }
        Ok(Self {
            stage: Some(stage),
            pause_snapshot: None,
            plan,
            sources,
            options,
            dest,
            smart,
            dedicated_output,
            assigned_targets: HashMap::new(),
            outputs: vec![],
            published: BTreeSet::new(),
            published_files: BTreeSet::new(),
            supplied_inputs: peers,
            root_inputs,
            attached: BTreeSet::new(),
            finished: false,
            publish_error: None,
            serial: 0,
            supplied,
            root_passwords: HashMap::new(),
            used_passwords: Vec::new(),
            deferred: Default::default(),
            verified_bytes: 0,
            estimated: false,
            publication: Default::default(),
            retained_matching_files: BTreeSet::new(),
            verified_split_parts: HashMap::new(),
        })
    }
    pub fn resume(
        &mut self,
        node: usize,
        skip: bool,
        password: Option<String>,
        settings: Option<Settings>,
    ) -> Result<(), String> {
        self.resume_with_password_choice(node, skip, password, settings, self.options.extraction_password_use.is_some())
    }

    pub fn resume_with_password_choice(
        &mut self,
        node: usize,
        skip: bool,
        password: Option<String>,
        settings: Option<Settings>,
        remember: bool,
    ) -> Result<(), String> {
        if let Some(password) = password.as_ref() {
            crate::engine_password::validate(password)?;
        }
        let limits = settings
            .map(Limits::from)
            .unwrap_or_else(|| self.plan.limits.clone());
        limits.validate()?;
        let item = self.plan.nodes.get(node).ok_or("深度解压项目不存在")?;
        if !matches!(item.state, State::Pending(_)) {
            return Err("该项目无需重试或保留".into());
        }
        if !skip && (item.depth > limits.depth || node >= limits.archives) {
            return Err("请先提高限制，或保留此压缩包继续".into());
        }
        self.plan.limits = limits;
        if skip {
            self.plan.skip(node)?;
        } else {
            self.plan.retry(node)?;
        }
        self.supplied.remove(&node);
        if !skip {
            if let Some(password) = password {
                if !remember {
                    self.used_passwords.retain(|(_, value)| value != &password);
                }
                self.supplied.insert(node, (password, remember));
            }
        }
        Ok(())
    }
    fn decode(&mut self, id: usize, ctl: &JobControl, remember: bool) -> Result<(), String> {
        let location = self.locator(id);
        let depth = self.plan.nodes[id].depth;
        let context = format!(
            "第 {} 层（上限 {} 层） · {}\n已处理 {} 个文件 · 累计解码 {:.2} GiB（上限 {:.2} GiB） · 已识别 {} 个压缩包",
            depth,
            self.plan.limits.depth,
            location.join(" → "),
            self.plan.decoded_files,
            self.plan.decoded_bytes as f64 / 1073741824.0,
            self.plan.limits.bytes as f64 / 1073741824.0,
            self.plan.nodes.len()
        );
        let archive = location.last().cloned().unwrap_or_default();
        *ctl.context.lock().unwrap_or_else(|e| e.into_inner()) = Some((context, DeepProgress { archive, depth }));
        let mut source = self
            .sources
            .get(&self.plan.nodes[id].source)
            .ok_or("压缩包来源已失效")?
            .clone();
        if matches!(source.kind, Kind::MissingFirst(_)) {
            let first = first_volume(&source.path)?;
            let kind = sniff(&first)?.ok_or("第一卷尚未识别为支持的压缩包；现有分卷已保留")?;
            source = Source {
                parts: vec![first.clone()],
                path: first,
                kind,
            };
            self.sources
                .insert(self.plan.nodes[id].source.clone(), source.clone());
        }
        if application_extension(&source.path) {
            self.plan.nodes[id].state = State::Protected;
            return Ok(());
        }
        if let Kind::Invalid(error) = &source.kind {
            return Err(error.clone());
        }
        let mut opts = self.options.clone();
        opts.extraction_password_use = (remember && opts.password.is_some())
            .then(|| Arc::new(ExtractionPasswordUse::default()));
        opts.control = Some(ctl.clone());
        opts.overwrite = "error".into();
        opts.zone_identifier = Some(crate::motw::archive_context(&source.path)?);
        if self.plan.nodes[id].parent.is_some() {
            opts.selected.clear();
            opts.reviewed_archive = None;
        }
        // A resumed root can outlive the tab and the original path.
        #[cfg(windows)]
        let _reviewed = super::ReviewedInput::checked(&source.path,opts.reviewed_archive.as_deref(),ctl)?;
        // Deep extraction calls the raw decoder, bypassing the ordinary
        // extraction entry point. Detect names on each node's own options:
        // never carry an inferred page into another root, child or retry.
        // An explicit user choice still wins, as in ordinary extraction.
        if opts.codepage.is_none() && matches!(source.kind, Kind::Archive) {
            let names = crate::zip_names::detect_controlled(&source.path, Some(ctl));
            ctl.check()?;
            opts.codepage = names.codepage(&opts);
        }
        let split_pins = self.plan.nodes[id]
            .parent
            .and_then(|_| open_exact_numbered_7z(&source.path, ctl));
        ctl.set(
            "deep-inspect",
            None,
            &format!(
                "第 {} 层 · {}",
                self.plan.nodes[id].depth,
                self.locator(id).join(" → ")
            ),
        );
        let selected = Selection::new(&opts.selected);
        let reserve = self.plan.limits.reserve_bytes;
        let stage = self.stage.as_ref().ok_or("恢复目录已关闭")?;
        self.serial += 1;
        let tree = stage.path().join(format!("node-{id}-{}", self.serial));
        let mut entries = Vec::new();
        let mut declared = None;
        let mut files = 0;
        let mut prepared = false;
        let mut protected = false;
        let archive = matches!(source.kind, Kind::Archive);
        let mut prepare = |inventory: &[Entry]| -> Result<PathBuf, String> {
            selected.ensure_complete(inventory)?;
            if application_container(inventory) {
                protected = true;
                return Err("检测到应用程序容器".into());
            }
            if opts.password.is_none()
                && inventory.iter().any(|e| e.encrypted && selected.contains(&e.name))
            {
                return Err("此压缩包需要密码".into());
            }
            let members = || inventory.iter().filter(|e| !e.is_dir && selected.contains(&e.name));
            files = members().count() as u64;
            declared = members().try_fold(0u64, |sum, e| {
                e.size_known.then(|| sum.checked_add(e.size)).flatten()
            });
            self.plan.preflight(files, declared)?;
            // Archive routes perform this check once the engine chooses
            // a direct writer or a particular private staging volume.
            if !archive {
                let required = declared.unwrap_or(65536).checked_add(reserve).ok_or("空间需求溢出")?;
                if !has_stage_space(stage.path(), required) {
                    return Err(super::RECOVERY_SPACE_HINT.into());
                }
            }
            fs::create_dir(&tree).map_err(|e| e.to_string())?;
            prepared = true;
            entries.extend_from_slice(inventory);
            Ok(tree.clone())
        };
        let result = match source.kind {
            Kind::Archive => with_zip_source(&string(&source.path)?, &opts, |p| {
                extract_raw_to(p, &opts, true, Some(reserve), prepare)
            })
            .map_err(|error| {
                if ctl.cancelled.load(Ordering::SeqCst) {
                    return error;
                }
                crate::volume_set::explain(&source.path.to_string_lossy(), error)
            })
            .map(|_| ()),
            Kind::Stream(format) => {
                let name = stream_name(&source.path)?;
                let inventory = [Entry {
                    name: name.clone(),
                    size: 0,
                    size_known: false,
                    is_dir: false,
                    packed_size: 0,
                    encrypted: false,
                    created: String::new(),
                    accessed: String::new(),
                    modified: String::new(),
                    crc: String::new(),
                    method: format.into(),
                    comment: String::new(),
                    attributes: String::new(),
                }];
                prepare(&inventory)?;
                decode_stream(
                    &source.path,
                    &tree.join(name),
                    format,
                    &opts,
                    self.plan.remaining_bytes(),
                    reserve,
                ).map(|_| ())
            }
            Kind::Invalid(ref error) => Err(error.clone()),
            Kind::MissingFirst(ref expected) => {
                Err(format!("缺少第一卷 {expected}；现有分卷已保留"))
            }
        };
        if protected {
            self.plan.nodes[id].state = State::Protected;
            return Ok(());
        }
        if !prepared {
            return result;
        }
        // Accounting survives decoder/checksum/cancellation failure and subsequent retries.
        let observed = measure(&tree, &JobControl::new())?;
        // Known-size failed native stages can be cleaned internally. Charge their full
        // selected declared work conservatively; this is not a hard decoder disk-write cap.
        let charged = declared.map_or(observed.1, |n| n.max(observed.1));
        self.estimated |= charged != observed.1;
        if result.is_ok() {
            self.verified_bytes = self.verified_bytes.saturating_add(observed.1);
        }
        let charge = self.plan.charge(files.max(observed.0), charged);
        result?;
        charge?;
        ctl.check()?;
        if let (Some(parent), Some(parts)) = (self.plan.nodes[id].parent, split_pins.as_deref()) {
            if let Some(proof) = confirmed_numbered_7z(parts, &opts) {
                let parent_tree = Path::new(
                    self.plan.nodes[parent]
                        .tree
                        .as_deref()
                        .ok_or("缺少分卷暂存目录")?,
                );
                let locator = self.locator(parent).join(" → ");
                for part in proof.iter().skip(1) {
                    if let Ok(relative) = part.path.strip_prefix(parent_tree) {
                        self.retained_matching_files
                            .remove(&format!("{locator} → {}", relative.display()));
                    }
                }
                self.verified_split_parts.insert(id, proof);
            }
        }
        ctl.check()?;
        self.discover(id, tree, &entries, &selected, ctl)?;
        if let Some((evidence, password)) = opts.extraction_password_use.zip(opts.password) {
            if evidence.verified(observed.0 as usize)
                && !self.used_passwords.iter().any(|(_, used)| used == &password)
            {
                self.used_passwords.push((self.plan.nodes[id].name.clone(), password));
            }
        }
        Ok(())
    }
    fn assemble(&mut self, id: usize) -> Result<(), String> {
        let node = self.plan.nodes[id].clone();
        let tree = PathBuf::from(node.tree.as_ref().ok_or("缺少解码目录")?);
        if let [child] = node.children.as_slice() {
            if self.plan.nodes[*child].state == State::Done && self.plan.fully_expanded(*child) {
                let mut archive_only = node.archive_only;
                if let Some(parts) = self.verified_split_parts.get(child) {
                    if parts.iter().any(|part| !part.unchanged()) {
                        return Err("已校验的暂存分卷发生变化，恢复结果已保留".into());
                    }
                    let mut entries = vec![];
                    collect_entries(&tree, &tree, &mut entries, &JobControl::new())?;
                    archive_only = entries.iter().all(|entry| {
                        validate_name(&entry.name).is_ok_and(|relative| {
                            let path = tree.join(relative);
                            parts.iter().any(|part| {
                                if entry.is_dir {
                                    part.path.starts_with(&path)
                                } else {
                                    part.path == path
                                }
                            })
                        })
                    });
                }
                if archive_only {
                    let child_tree = self.plan.nodes[*child].tree.clone().ok_or("缺少内层结果")?;
                    self.plan.assembled(id, child_tree);
                    return Ok(());
                }
            }
        }
        for child in &node.children {
            if self.plan.nodes[*child].state != State::Done {
                continue;
            }
            let source = self
                .sources
                .get(&self.plan.nodes[*child].source)
                .ok_or("缺少内层来源")?;
            let mut child_tree = PathBuf::from(
                self.plan.nodes[*child]
                    .tree
                    .as_ref()
                    .ok_or("缺少内层结果")?,
            );
            let parent = source.path.parent().ok_or("缺少内层父目录")?;
            let mut entries = vec![];
            collect_entries(&child_tree, &child_tree, &mut entries, &JobControl::new())?;
            let destination = crate::smart_extract::destination(
                &string(&source.path)?,
                &string(parent)?,
                &entries,
                &EngineOptions::default(),
            )?;
            let stem = if Path::new(&destination) == parent {
                let folder = crate::smart_extract::archive_name(&string(&source.path)?)?;
                child_tree = child_tree.join(&folder);
                string(&parent.join(folder))?
            } else {
                destination
            };
            let mut target = PathBuf::from(&stem);
            let mut suffix = 2;
            while target.exists() {
                target = parent.join(format!(
                    "{} ({suffix})",
                    Path::new(&stem)
                        .file_name()
                        .unwrap_or_default()
                        .to_string_lossy()
                ));
                suffix += 1;
            }
            if !self.attached.contains(child) {
                fs::rename(&child_tree, &target).map_err(|e| e.to_string())?;
                self.plan.nodes[*child].tree = Some(string(&target)?);
                self.attached.insert(*child);
            }
            // Remove only decoded, session-owned intermediates whose entire subtree expanded.
            if self.plan.fully_expanded(*child) {
                if let Some(parts) = self.verified_split_parts.get(child) {
                    if parts.iter().any(|part| !part.unchanged()) {
                        return Err("已校验的暂存分卷发生变化，恢复结果已保留".into());
                    }
                    for part in parts {
                        remove_private_file(&part.path)?;
                    }
                } else {
                    for part in &source.parts {
                        remove_private_file(part)?;
                    }
                }
            }
        }
        self.plan.assembled(id, string(&tree)?);
        Ok(())
    }
    pub fn drive(&mut self, ctl: &JobControl) -> Result<Report, String> {
        let result = self.drive_inner(ctl);
        self.options.password = None;
        *ctl.context.lock().unwrap_or_else(|e| e.into_inner()) = None;
        result
    }

    pub fn used_passwords(&self) -> impl Iterator<Item = (&str, &str)> {
        self.used_passwords.iter().map(|(label, password)| (label.as_str(), password.as_str()))
    }
    fn drive_inner(&mut self, ctl: &JobControl) -> Result<Report, String> {
        loop {
            ctl.check()?;
            if let Some(id) = self.plan.assembly_ready() {
                if let Err(error) = self.assemble(id) {
                    self.plan.pending(id, error);
                }
                continue;
            }
            let Some(id) = self.plan.next() else {
                // Process the explicitly resumed child before claiming more
                // slots for its siblings. Its own tree may need discovery.
                if self.resume_discovery(ctl)? {
                    continue;
                }
                break;
            };
            let (password, remember) = self.supplied.remove(&id)
                .map(|(value, remember)| (Some(value), remember))
                .unwrap_or((None, false));
            self.options.password = password;
            let result = self.decode(id, ctl, remember);
            let password = self.options.password.take();
            if result.is_ok() && self.plan.nodes[id].parent.is_none() {
                if let Some(password) = password {
                    self.root_passwords.insert(id, password);
                }
            }
            ctl.check()?;
            if let Err(error) = result {
                self.plan.pending(id, error);
            }
        }
        self.publish(ctl)?;
        Ok(self.report())
    }
    fn publish(&mut self, ctl: &JobControl) -> Result<(), String> {
        self.publish_error = None;
        let ready: Vec<_> = self
            .plan
            .roots
            .iter()
            .copied()
            .filter(|id| !self.published.contains(id) && self.plan.nodes[*id].state == State::Done)
            .collect();
        if !ready.is_empty() {
            // Keep previously discovered members and include any newly supplied volumes.
            let mut directories = HashMap::new();
            let mut complete = true;
            for path in &self.supplied_inputs {
                complete &= add_root_family(path, &mut self.root_inputs, &mut directories);
            }
            let protection = file_workspace::DeepInputProtection::new(&self.root_inputs, complete);
            match protection {
                Ok(protection) => {
                    let mut errors = Vec::new();
                    for id in ready {
                        ctl.check()?;
                        if let Err(error) = self.publish_root(id, ctl, &protection) {
                            ctl.check()?;
                            errors.push(format!("{}：{error}", self.plan.nodes[id].name));
                        }
                    }
                    if !errors.is_empty() {
                        self.publish_error = Some(errors.join("\n"));
                    }
                }
                Err(error) => self.publish_error = Some(error),
            }
        }
        self.finished = self.publish_error.is_none()
            && self.plan.complete()
            && self.plan.roots.iter().all(|id| {
                self.published.contains(id)
                    || matches!(
                        self.plan.nodes[*id].state,
                        State::Skipped | State::Protected
                    )
            });
        Ok(())
    }
    fn publish_root(
        &mut self,
        id: usize,
        ctl: &JobControl,
        protection: &file_workspace::DeepInputProtection,
    ) -> Result<(), String> {
        let tree = PathBuf::from(self.plan.nodes[id].tree.as_ref().ok_or("缺少最终结果")?);
        let mut entries = vec![];
        collect_entries(&tree, &tree, &mut entries, ctl)?;
        let mut opts = self.options.clone();
        opts.selected.clear();
        opts.control = Some(ctl.clone());
        let source = self
            .sources
            .get(&self.plan.nodes[id].source)
            .ok_or("缺少原包来源")?;
        let base = self
            .dest
            .clone()
            .unwrap_or_else(|| source.path.parent().unwrap_or(&source.path).to_path_buf());
        let folder = crate::smart_extract::archive_name(&string(&source.path)?)?;
        let target = if self.smart {
            PathBuf::from(crate::smart_extract::destination(
                &string(&source.path)?,
                &string(&base)?,
                &entries,
                &opts,
            )?)
        } else {
            base.join(crate::extract::relative_path(&folder)?)
        };
        let mut roots = entries.iter().filter(|entry| !entry.name.contains('/'));
        let wrapper = if target == base && self.dedicated_output {
            let wrapper = roots.next().ok_or("已校验的顶层目录发生变化")?;
            if !wrapper.is_dir || roots.next().is_some() {
                return Err("已校验的顶层目录发生变化".into());
            }
            Some(wrapper.name.as_str())
        } else {
            None
        };
        let target = wrapper.map_or(target, |wrapper| base.join(wrapper));
        let inputs = entries.iter().filter(|entry| {
            if let Some(wrapper) = wrapper {
                entry.name.strip_prefix(wrapper).and_then(|name| name.strip_prefix('/'))
                    .is_some_and(|name| !name.contains('/'))
            } else {
                !entry.name.contains('/')
            }
        }).map(|entry| validate_name(&entry.name).and_then(|path| string(&tree.join(path))))
            .collect::<Result<Vec<_>, _>>()?;
        let bytes = entries.iter().filter(|entry| !entry.is_dir).try_fold(0u64, |size, entry| {
            size.checked_add(entry.size).ok_or("空间需求溢出")
        })?;
        if !has_stage_space(
            base.ancestors()
                .find(|p| p.is_dir())
                .ok_or("目标路径无效")?,
            bytes.saturating_add(self.plan.limits.reserve_bytes),
        ) {
            return Err("目标磁盘空间不足，已校验结果保留在恢复目录".into());
        }
        let mut guards = CheckedDirectories::default();
        let target = if self.dedicated_output {
            guards.create_dirs(&base)?;
            if let Some(assigned) = self.assigned_targets.get(&id) {
                guards.create_dirs(assigned)?;
                assigned.clone()
            } else {
                let name = ordinary_name(&target);
                let mut chosen = None;
                for suffix in 1..10000 {
                    let candidate = if suffix == 1 {
                        target.clone()
                    } else {
                        base.join(format!("{name} ({suffix})"))
                    };
                    match fs::create_dir(&candidate) {
                        Ok(()) => {
                            chosen = Some(candidate);
                            break;
                        }
                        Err(error) if error.kind() == std::io::ErrorKind::AlreadyExists => continue,
                        Err(error) => return Err(error.to_string()),
                    }
                }
                let chosen = chosen.ok_or("未找到可用的专属输出目录名称")?;
                self.assigned_targets.insert(id, chosen.clone());
                chosen
            }
        } else {
            guards.create_dirs(&target)?;
            target
        };
        drop(guards); // The existing copier acquires its own publication-compatible pins.
        ctl.set(
            "deep-publish",
            None,
            "正在保存已校验的解压结果；取消后已保存的文件会保留",
        );
        let output = string(&target)?;
        let before = self.publication.len();
        let result = if inputs.is_empty() {
            Ok(0)
        } else {
            file_workspace::copy_for_deep(
                &inputs,
                &output,
                &opts,
                &mut self.publication,
                protection,
            )
            .map(|result| result.skipped)
        };
        if (matches!(result, Ok(0)) || self.publication.len() > before)
            && !self.outputs.contains(&output)
        {
            self.outputs.push(output);
        }
        let skipped = result?;
        if skipped > 0 {
            return Err(format!(
                "{skipped} 个同名项目已跳过；完整结果保留在恢复目录"
            ));
        }
        self.published.insert(id);
        if entries.iter().any(|entry| !entry.is_dir) {
            self.published_files.insert(id);
        }
        Ok(())
    }
    pub fn recovery_location(&self) -> Option<&Path> {
        self.stage.as_ref().map(ShellDragDirectory::path)
    }

    /// The in-memory snapshot follows the session. A later pause must never
    /// silently expand what the original on-disk receipt permits recycling.
    pub fn record_recovery(&mut self, first: bool) -> Result<(), String> {
        let stage = self.stage.as_ref().ok_or("恢复目录已关闭")?;
        self.pause_snapshot = None;
        let _pin = stage.pin_for_read()?;
        let folder = super::recovery_files::snapshot(stage.path())?;
        self.pause_snapshot = Some(folder.revision.clone());
        if first { super::recovery_files::record(stage.path(), &folder)?; }
        Ok(())
    }

    pub fn verify_recovery(&self) -> Result<(), String> {
        let stage = self.stage.as_ref().ok_or("恢复目录已关闭")?;
        let _pin = stage.pin_for_read()?;
        let expected = self.pause_snapshot.as_ref().ok_or("无法确认恢复文件，请先取回所需文件再重新解压")?;
        if super::recovery_files::snapshot(stage.path())?.revision != *expected {
            return Err("恢复文件已变化，已停止续试。请取回所需文件，再重新解压。".into());
        }
        Ok(())
    }

    pub fn report(&self) -> Report {
        let pending = self
            .plan
            .nodes
            .iter()
            .enumerate()
            .filter_map(|(id, node)| {
                if let State::Pending(reason) = &node.state {
                    let ancestry = self.locator(id);
                    Some(Pending {
                        node: id,
                        name: node.name.clone(),
                        source: ancestry.join(" → "),
                        ancestry,
                        reason: reason.clone(),
                    })
                } else {
                    None
                }
            })
            .collect::<Vec<_>>();
        let protected_archives = self
            .plan
            .nodes
            .iter()
            .filter(|n| n.state == State::Protected)
            .map(|n| n.name.clone())
            .collect::<Vec<_>>();
        let mut retained_root_indices = Vec::new();
        let retained = self
            .plan
            .nodes
            .iter()
            .enumerate()
            .filter(|(id, node)| {
                (node.parent.is_some() && !self.plan.fully_expanded(*id))
                    || (node.parent.is_none() && node.state == State::Skipped)
            })
            .enumerate()
            .map(|(row, (id, node))| {
                if node.parent.is_none() {
                    retained_root_indices.push(row);
                }
                self.locator(id).join(" → ")
            })
            .collect::<Vec<_>>();
        let deferred = self.deferred_files();
        let undiscovered_sources = self.plan.undiscovered_sources + deferred;
        let partial = !pending.is_empty()
            || !retained.is_empty()
            || self.plan.nodes.iter().any(|n| n.state == State::Skipped)
            || self.publish_error.is_some()
            || undiscovered_sources > 0;
        let mut summary = if matches!(pending.as_slice(), [node] if node.reason == super::ReviewedInput::STALE) {
            format!("已保存 {} 个文件。原包版本无法确认，请结束会话并重新选择原包。", self.publication.len())
        } else if !pending.is_empty() {
            format!(
                "已处理 {} 个压缩包，已保存 {} 个文件；{} 项等待重试或保留。未保存的已校验结果保留在恢复目录。",
                self.plan
                    .nodes
                    .iter()
                    .filter(|n| matches!(n.state, State::Done | State::Waiting | State::Discovering))
                    .count(),
                self.publication.len(),
                pending.len()
            )
        } else if self.publish_error.is_some() {
            format!(
                "已保存 {} 个文件。未保存的已校验数据保留在恢复目录。请按错误提示排查后重新保存。",
                self.publication.len()
            )
        } else if partial {
            let mut message = format!("深度解压已结束，已保存 {} 个文件。", self.publication.len());
            if !retained_root_indices.is_empty() {
                message.push_str("跳过的初始压缩包已保留。");
            }
            if retained.len() > retained_root_indices.len() {
                message.push_str("未展开的内层压缩包已保留。");
            }
            message
        } else {
            format!(
                "深度解压完成，已保存 {} 个文件；原压缩包已保留。",
                self.publication.len()
            )
        };
        if deferred > 0 {
            summary.push_str(&format!(
                " 还有 {deferred} 个文件尚未检查。提高压缩包数后可继续检查。"
            ));
        }
        if self.plan.undiscovered_sources > 0 {
            summary.push_str(&format!(
                " 另有 {} 个文件未检查是否为压缩包，已按原样保留。",
                self.plan.undiscovered_sources
            ));
        }
        if !self.retained_matching_files.is_empty() {
            summary.push_str(&format!(
                " 另保留 {} 个同名匹配文件，未凭文件名推断分卷身份。",
                self.retained_matching_files.len()
            ));
        }
        Report {
            destination: self
                .outputs
                .first()
                .cloned()
                .or_else(|| self.dest.as_ref().map(|dest| dest.display().to_string()))
                .unwrap_or_default(),
            outputs: self.outputs.clone(),
            files: self.publication.len(),
            partial,
            pending,
            recovery_path: (!self.finished)
                .then(|| self.stage.as_ref().unwrap().path().display().to_string()),
            decoded_bytes: self.plan.decoded_bytes,
            decoded_files: self.plan.decoded_files,
            archives: self.plan.nodes.len(),
            max_depth: self
                .plan
                .nodes
                .iter()
                .map(|node| node.depth)
                .max()
                .unwrap_or(0),
            summary,
            retained_archives: retained,
            retained_root_indices,
            undiscovered_sources,
            publish_error: self.publish_error.clone(),
            finished: self.finished,
            accounted_bytes: self.plan.decoded_bytes,
            verified_output_bytes: self.verified_bytes,
            accounting_estimated: self.estimated,
            protected_archives,
            retained_matching_files: self.retained_matching_files.iter().cloned().collect(),
        }
    }
    /// Only hand fully expanded and published roots to the desktop's identity
    /// guards. A resolved volume alias or protected container is never a source.
    pub fn for_each_recyclable_root(
        &self,
        mut confirm: impl FnMut(&Path, Option<&str>) -> Result<(), String>,
    ) -> Result<(), String> {
        if !self.finished
            || !self.options.selected.is_empty()
            || self.plan.roots.len() != self.supplied_inputs.len()
            || self.plan.undiscovered_sources != 0
            || !self.retained_matching_files.is_empty()
        {
            return Err("任务未完整展开，或包含无法确认的来源，原压缩包已保留".into());
        }
        for id in &self.plan.roots {
            let source = &self.sources[&self.plan.nodes[*id].source];
            if !self.published_files.contains(id)
                || !self.plan.fully_expanded(*id)
                || source.parts.len() != 1
                || !self.supplied_inputs.contains(&source.path)
            {
                return Err("无法确认原压缩包为已完整解压的单卷，原压缩包已保留".into());
            }
            confirm(&source.path, self.root_passwords.get(id).map(String::as_str))?;
        }
        Ok(())
    }
    fn locator(&self, mut id: usize) -> Vec<String> {
        let mut parts = vec![];
        loop {
            let node = &self.plan.nodes[id];
            if let Some(parent) = node.parent {
                parts.push(node.name.clone());
                id = parent;
            } else {
                parts.push(
                    self.sources
                        .get(&node.source)
                        .map(|s| s.path.display().to_string())
                        .unwrap_or_else(|| node.name.clone()),
                );
                break;
            }
        }
        parts.reverse();
        parts
    }
    pub fn retry_publication(&mut self, overwrite: String) -> Result<(), String> {
        if !["error", "overwrite", "skip", "rename"].contains(&overwrite.as_str()) {
            return Err("同名文件处理方式无效".into());
        }
        self.options.overwrite = overwrite;
        Ok(())
    }
}
fn remove_private_file(path: &Path) -> Result<(), String> {
    match fs::metadata(path) {
        Ok(meta) => {
            if meta.permissions().readonly() {
                let mut permissions = meta.permissions();
                permissions.set_readonly(false);
                fs::set_permissions(path, permissions).map_err(|e| e.to_string())?;
            }
            fs::remove_file(path).map_err(|e| e.to_string())
        }
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => Ok(()),
        Err(error) => Err(error.to_string()),
    }
}
fn collect_entries(
    base: &Path,
    path: &Path,
    out: &mut Vec<Entry>,
    ctl: &JobControl,
) -> Result<(), String> {
    ctl.check()?;
    for child in fs::read_dir(path).map_err(|e| e.to_string())? {
        let child = child.map_err(|e| e.to_string())?;
        let meta = child.metadata().map_err(|e| e.to_string())?;
        let p = child.path();
        out.push(Entry {
            name: p
                .strip_prefix(base)
                .map_err(|e| e.to_string())?
                .to_string_lossy()
                .replace('\\', "/"),
            size: meta.len(),
            size_known: true,
            is_dir: meta.is_dir(),
            packed_size: 0,
            encrypted: false,
            created: String::new(),
            accessed: String::new(),
            modified: String::new(),
            crc: String::new(),
            method: String::new(),
            comment: String::new(),
            attributes: String::new(),
        });
        if meta.is_dir() {
            collect_entries(base, &p, out, ctl)?;
        }
    }
    Ok(())
}

fn decode_stream(
    path: &Path,
    target: &Path,
    format: &str,
    opts: &EngineOptions,
    limit: u64,
    reserve: u64,
) -> Result<(), String> {
    use crate::engine_password::PasswordInput;
    use std::sync::mpsc;
    let ctl = control(opts);
    ctl.check()?;
    let source_guard = crate::engine_stream::pin(path)?;
    let mut command = Command::new(executable()?);
    command
        .args(["x", "-so", "-y", "-sccUTF-8", "-spd", "-bso0", "-bsp0"])
        .arg(format!("-t{format}"));
    if let Some(threads) = opts.threads {
        command.arg(format!("-mmt={threads}"));
    }
    let errors = tempfile::tempfile().map_err(|e| e.to_string())?;
    command
        .arg("--")
        .arg(path)
        .stdin(if opts.password.is_some() {
            Stdio::piped()
        } else {
            Stdio::null()
        })
        .stdout(Stdio::piped())
        .stderr(errors.try_clone().map_err(|e| e.to_string())?);
    use std::os::windows::process::CommandExt;
    command.creation_flags(0x08000000);
    let mut output = File::options()
        .write(true)
        .create_new(true)
        .open(target)
        .map_err(|e| e.to_string())?;
    let mut child = super::spawn_archive_process(&mut command).map_err(|e| e.to_string())?;
    let password = if let Some(password) = opts.password.as_deref() {
        match PasswordInput::spawn(&mut child, password) {
            Ok(v) => Some(v),
            Err(e) => {
                let _ = child.kill();
                let _ = child.wait();
                return Err(e);
            }
        }
    } else {
        None
    };
    let Some(mut stdout) = child.stdout.take() else {
        let _ = child.kill();
        let _ = child.wait();
        return Err("解码输出不可用".into());
    };
    let disk = target.parent().ok_or("缺少解码目标")?.to_owned();
    let worker_ctl = ctl.clone();
    let (tx, rx) = mpsc::sync_channel(1);
    let worker = std::thread::spawn(move || {
        let attempt =
            crate::deep_stream_copy::copy_bounded(&mut stdout, &mut output, limit, &mut |next| {
                worker_ctl.check()?;
                if !has_stage_space(&disk, reserve.saturating_add(next)) {
                    return Err("磁盘剩余空间不足，已停止解码".into());
                }
                Ok(())
            });
        let _ = tx.send(attempt.error.is_some());
        attempt
    });
    let status = loop {
        if let Err(e) = ctl.check() {
            break Err(e);
        }
        if rx.try_recv() == Ok(true) {
            break Ok(None);
        }
        match child.try_wait() {
            Ok(Some(s)) => break Ok(Some(s)),
            Ok(None) => {
                if let Err(e) = wait_for_process(&child, Duration::from_millis(20)) {
                    break Err(e.to_string());
                }
            }
            Err(e) => break Err(e.to_string()),
        }
    };
    if !matches!(&status, Ok(Some(_))) {
        let _ = child.kill();
        let _ = child.wait();
    }
    let attempt = worker.join().map_err(|_| "解码输出线程异常")?;
    if let Some(password) = password {
        password.finish()?;
    }
    drop(source_guard);
    if let Some(error) = attempt.error {
        return Err(error);
    }
    let status = status?.ok_or("解码已中断")?;
    if !status.success() {
        let mut errors = errors;
        errors.rewind().map_err(|e| e.to_string())?;
        let mut message = String::new();
        let _ = errors.take(4096).read_to_string(&mut message);
        return Err(format!("解码或校验失败：{}", message.trim()));
    }
    ctl.check()
}
