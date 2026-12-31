//! Stable JSON command contract shared by CLI and the GUI being designed.
use crate::{engine::{self, EngineOptions}, services};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::path::PathBuf;

#[derive(Clone, Default, Deserialize, Serialize)]
#[serde(default, deny_unknown_fields)]
pub struct Request {
    pub operation: String,
    pub path: String,
    pub dest: String,
    pub format: String,
    pub inputs: Vec<String>,
    pub options: EngineOptions,
    pub name: String,
    #[cfg(windows)]
    pub link_kind: Option<engine::file_workspace::LinkKind>,
    pub wsl_target: Option<String>,
    #[cfg(windows)]
    pub link_receipt: Option<engine::file_workspace::LinkReceipt>,
    pub link_target: Option<String>,
    pub stream_revision: Option<String>,
    #[cfg(windows)]
    pub stream_exports: Vec<engine::file_workspace::StreamExportItem>,
    pub label: String,
    pub password_id: Option<String>,
    pub candidates: Vec<String>,
    pub charset: Option<String>,
    pub min_length: Option<usize>,
    pub max_length: Option<usize>,
    pub max_attempts: Option<usize>,
    pub max_bytes: Option<u64>,
    pub smart: bool,
    pub detect_header_encryption: bool,
    pub capture_revision: bool,
    pub allow_unencrypted_projection: bool,
    pub require_selection: bool,
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub require_new_folder: bool,
    pub hashes: Vec<String>,
    pub benchmark: Option<engine::benchmark::Options>,
    #[cfg(all(windows,target_pointer_width="64"))]
    pub deep: Option<engine::deep_extract::Settings>,
    pub deep_session: Option<u64>,
    pub deep_node: Option<usize>,
    pub deep_skip: bool,
    #[cfg(windows)]
    pub source_archive: Option<engine::archive_export::Source>,
}

pub fn vault_path() -> Result<PathBuf, String> {
    services::Vault::default_path()
}

/// Project only the root representatives and optional selected item. The engine
/// revalidates the complete inventory independently when extracting.
pub fn projected_extraction_location(
    path: &str, smart: bool, roots: &[(String, bool)], member: Option<&str>,
) -> Result<String, String> {
    crate::smart_extract::projected_location(path, smart, roots, member)
}

/// Preview the directory actually shown after extraction using the same
/// selection, validation and wrapper rules as the publication path.
pub fn projected_listing_location(
    archive: &str, entries: &[engine::Entry], selected: Vec<String>,
) -> Result<String, String> {
    let options = EngineOptions { selected, ..Default::default() };
    let layout = crate::smart_extract::layout(archive, "", entries, &options)?;
    layout.projected(None)
}

/// For a single selection the destination field and copy command include
/// the member itself. A whole archive or several items share the directory.
pub fn projected_listing_output(
    archive: &str, entries: &[engine::Entry], selected: Vec<String>, smart: bool,
) -> Result<String, String> {
    let options = EngineOptions { selected, ..Default::default() };
    let member = match options.selected.as_slice() {
        [name] => Some(name.as_str()),
        _ => None,
    };
    let layout = if smart {
        crate::smart_extract::layout(archive, "", entries, &options)?
    } else {
        crate::smart_extract::Layout::default()
    };
    layout.projected(member)
}

pub fn list_archive(path:&str,opts:&EngineOptions)->Result<Vec<engine::Entry>,String>{
    let result=list_archive_once(path,opts);
    #[cfg(windows)]
    if result.is_err() && engine::recover_interrupted_edit(std::path::Path::new(path))? {
        return list_archive_once(path,opts);
    }
    result
}
pub fn list_archive_once(path:&str,opts:&EngineOptions)->Result<Vec<engine::Entry>,String>{
    list_archive_by_format(path,opts).map_err(|error|crate::volume_set::explain(path,error))
}
fn list_archive_by_format(path:&str,opts:&EngineOptions)->Result<Vec<engine::Entry>,String>{
    let detected=with_name_codepage(path,opts);
    let opts=detected.as_ref().unwrap_or(opts);
    let policy=crate::machine_policy::scope();
    if policy.restricted() { return engine::list(path, opts); }
    if crate::rare::supports(path){return crate::rare::list(path,opts);}
    if crate::envelopes::is_supported(path){return crate::envelopes::list(path,opts);}
    if crate::stream_formats::is_supported(path){return crate::stream_formats::list(path,opts);}
    if let Some(data)=crate::installer::recognize(path)? {return crate::installer::list(&data);}
    if crate::korean::is_supported(path){crate::korean::list(path,opts)}else if crate::legacy::is_supported(path){crate::legacy::list(path,opts)}else{engine::list(path,opts)}
}
/// ZIPs whose unflagged names are all UTF-8 (macOS, Java, Linux tools) are read
/// as UTF-8 unless the user chose a code page. Names then match in every
/// operation: list, extract, test, preview, delete and rename.
pub(crate) fn with_name_codepage(path:&str,opts:&EngineOptions)->Option<EngineOptions>{
    if opts.codepage.is_some() { return None; }
    let codepage = crate::zip_names::detect(path).codepage(opts)?;
    Some(EngineOptions { codepage: Some(codepage), ..opts.clone() })
}
pub fn test_archive(path:&str,opts:&EngineOptions)->Result<(),String>{
    let detected = with_name_codepage(path, opts);
    test_archive_by_format(path, detected.as_ref().unwrap_or(opts))
        .map_err(|error| crate::volume_set::explain(path, error))
}
fn test_archive_by_format(path:&str,opts:&EngineOptions)->Result<(),String>{
    let policy = crate::machine_policy::scope();
    if policy.restricted() { return engine::test(path, opts); }
    if crate::rare::supports(path){return crate::rare::test(path,opts);}
    if crate::envelopes::is_supported(path){return crate::envelopes::test(path,opts);}
    if crate::stream_formats::is_supported(path){return crate::stream_formats::test(path,opts);}
    if let Some(data)=crate::installer::recognize(path)? {return crate::installer::test(&data,opts);}
    if crate::korean::is_supported(path){crate::korean::test(path,opts)}else if crate::legacy::is_supported(path){crate::legacy::test(path,opts)}else{engine::test(path,opts)}
}
pub fn extract_archive(path:&str,dest:&str,opts:&EngineOptions)->Result<usize,String>{
    extract_archive_inner(path,dest,opts,false,false)
}
#[cfg(windows)]
pub(crate) fn extract_archive_for_export(path:&str,dest:&str,opts:&EngineOptions)->Result<usize,String>{
    extract_archive_inner(path,dest,opts,true,false)
}
fn extract_archive_inner(path:&str,dest:&str,opts:&EngineOptions,export:bool,allow_unencrypted_projection:bool)->Result<usize,String>{
    let detected = with_name_codepage(path, opts);
    let opts = detected.as_ref().unwrap_or(opts);
    extract_archive_by_format(path, dest, opts, export, allow_unencrypted_projection)
        .map_err(|error| crate::volume_set::explain(path, error))
}
fn extract_archive_by_format(path:&str,dest:&str,opts:&EngineOptions,export:bool,allow_unencrypted_projection:bool)->Result<usize,String>{
    let policy = crate::machine_policy::scope();
    if policy.restricted() { return engine::extract_with_projection(path, dest, opts, allow_unencrypted_projection); }
    let mut inherited = opts.clone();
    if inherited.zone_identifier.is_none() { inherited.zone_identifier = Some(crate::motw::archive_context(std::path::Path::new(path))?); }
    let opts = &inherited;
    if crate::rare::supports(path){return crate::rare::extract(path,dest,opts);}
    if crate::envelopes::is_supported(path){return crate::envelopes::extract(path,dest,opts);}
    if crate::stream_formats::is_supported(path) {
        return if export {
            crate::stream_formats::extract_for_export(path, dest, opts)
        } else {
            crate::stream_formats::extract(path, dest, opts)
        };
    }
    if let Some(data)=crate::installer::recognize(path)? {
        return if export {
            crate::installer::extract_for_export(&data, dest, opts)
        } else {
            crate::installer::extract(&data, dest, opts)
        };
    }
    let korean = crate::korean::is_supported(path);
    if korean || crate::legacy::is_supported(path) {
        // These decoders need a complete stage to prove solid/split members.
        let mut complete;
        let options = if export {
            complete = inherited.clone();
            complete.selected.clear();
            &complete
        } else {
            opts
        };
        return if korean {
            crate::korean::extract(path, dest, options)
        } else {
            crate::legacy::extract(path, dest, options)
        };
    }
    engine::extract_with_projection(path,dest,opts,allow_unencrypted_projection)
}
pub fn preview_archive(path:&str,name:&str,opts:&EngineOptions)->Result<Vec<u8>,String>{
    preview_archive_limited(path, name, opts, 32 * 1024 * 1024)
}

pub fn preview_archive_limited(path: &str, name: &str, opts: &EngineOptions, limit: u64) -> Result<Vec<u8>, String> {
    if limit == 0 || limit > 32 * 1024 * 1024 { return Err("invalid archive preview limit".into()); }
    let detected = with_name_codepage(path, opts);
    let opts = detected.as_ref().unwrap_or(opts);
    let policy = crate::machine_policy::scope();
    let bytes = if policy.restricted() {
        engine::preview_limited(path, name, opts, limit)
    } else if crate::rare::supports(path) {
        crate::rare::preview(path, name, opts)
    } else if crate::envelopes::is_supported(path) {
        crate::envelopes::preview(path, name, opts)
    } else if crate::stream_formats::is_supported(path) {
        crate::stream_formats::preview(path, name, opts)
    } else if let Some(data) = crate::installer::recognize(path)? {
        crate::installer::preview(&data, name, opts)
    } else if crate::korean::is_supported(path) {
        crate::korean::preview(path, name, opts)
    } else if crate::legacy::is_supported(path) {
        crate::legacy::preview(path, name, opts)
    } else {
        engine::preview_limited(path, name, opts, limit)
    }?;
    if bytes.len() as u64 > limit { return Err("preview exceeds size limit".into()); }
    policy.validate_output()?;
    Ok(bytes)
}

#[derive(Debug, Serialize)]
#[serde(untagged)]
pub enum OperationResponse {
    Listing {
        #[serde(serialize_with = "serialize_listing_entries")]
        entries: Vec<engine::Entry>,
        #[serde(skip_serializing_if = "Option::is_none")]
        header_encrypted: Option<bool>,
        #[serde(skip_serializing_if = "Option::is_none")]
        archive_revision: Option<String>,
        #[serde(skip_serializing_if = "engine::browse::Details::hide_from_cli")]
        details: engine::browse::Details,
        #[serde(skip)]
        legacy_names: bool,
        #[serde(skip)]
        multi_volume: bool,
    },
    Json(Value),
}

fn serialize_listing_entries<S: serde::Serializer>(entries: &[engine::Entry], serializer: S) -> Result<S::Ok, S::Error> {
    // The public CLI and desktop wire format formerly serialized Value maps
    // in lexical key order. Keep that order while borrowing each entry.
    #[derive(Serialize)]
    struct Row<'a> {
        accessed: &'a str, attributes: &'a str, comment: &'a str, crc: &'a str, created: &'a str, encrypted: bool,
        is_dir: bool, method: &'a str, modified: &'a str, name: &'a str,
        packed_size: u64, size: u64, size_known: bool,
    }
    serializer.collect_seq(entries.iter().map(|entry| {
        let engine::Entry { accessed, attributes, comment, crc, created, encrypted, is_dir, method, modified, name, packed_size, size, size_known } = entry;
        Row { accessed, attributes, comment, crc, created, encrypted: *encrypted, is_dir: *is_dir, method,
              modified, name, packed_size: *packed_size, size: *size, size_known: *size_known }
    }))
}

/// Compatibility entry point for callers that inspect or mutate the JSON tree.
pub fn execute(r: Request) -> Result<Value, String> {
    match execute_request(r)? {
        OperationResponse::Listing { entries, header_encrypted, archive_revision, details, .. } => {
            let mut result = json!({ "entries": entries });
            if !details.hide_from_cli() { result["details"] = json!(details); }
            if let Some(encrypted) = header_encrypted {
                result["header_encrypted"] = json!(encrypted);
            }
            if let Some(revision) = archive_revision {
                result["archive_revision"] = json!(revision);
            }
            Ok(result)
        },
        OperationResponse::Json(value) => Ok(value),
    }
}

/// No shell commands or arbitrary application execution are accepted here.
pub fn execute_request(mut r: Request) -> Result<OperationResponse, String> {
    if r.require_selection && (r.options.selected.is_empty() || r.options.selected.iter().any(|s| s.is_empty())) {
        return Err("选中项目为空，请重新选择。".into());
    }
    if r.options.preserve_input_atime && !matches!(r.operation.as_str(),"add"|"archive-add"|"archive-move"|"create") {
        return Err("此操作尚未覆盖输入访问时间保护，未执行操作".into());
    }
    if r.operation != "add" && r.options.update_mode != engine::UpdateMode::Add {
        return Err("更新模式仅适用于添加文件".into());
    }
    let archive_operation = matches!(r.operation.as_str(), "capabilities" | "archive-properties" | "list" | "test" | "extract" | "create" | "add" | "archive-add" | "archive-move" | "archive-copy" | "archive-export" | "delete" | "rename" | "preview" | "repair" | "repair-rar" | "salvage-zip" | "comment-get" | "comment-set");
    let policy = archive_operation.then(crate::machine_policy::scope);
    let restricted = policy.as_ref().is_some_and(|p| p.restricted());
    if let Some(id) = &r.password_id {
        if r.options.password.is_some() { return Err("choose password or password_id, not both".into()); }
        r.options.password = Some(services::Vault::open(vault_path()?)?.password_book_password(id)?);
    }
    #[cfg(windows)]
    if let Some(check) = r.options.created_check.take() {
        if r.operation != "test" || r.options.reviewed_archive.is_some() || !r.options.selected.is_empty() {
            return Err(engine::created_output::UNCONFIRMED.into());
        }
        let (revision, bytes) = engine::ReviewedInput::test_created(
            std::path::Path::new(&r.path), &check, &r.options,
            |path| test_archive(path, &r.options),
        )?;
        return Ok(OperationResponse::Json(json!({
            "valid":true, "archive_revision":revision, "archive_bytes":bytes
        })));
    }
    if r.operation == "list" {
        // An ordinary open can fall back to browsing without a revision.
        // Reinterpreting reviewed names must keep the original input pinned,
        // including all of its volumes, before the first name is decoded.
        #[cfg(windows)]
        let pin = if let Some(expected) = r.options.reviewed_archive.as_deref() {
            engine::ReviewedInput::checked(std::path::Path::new(&r.path), Some(expected),
                &r.options.control.clone().unwrap_or_default())?
        } else if r.capture_revision {
            engine::ReviewedInput::capture(std::path::Path::new(&r.path),
                &r.options.control.clone().unwrap_or_default()).ok()
        } else {
            None
        };
        #[cfg(windows)]
        let archive_revision = r.capture_revision.then(|| pin.as_ref().map_or("", |p| p.revision()).to_owned());
        #[cfg(not(windows))]
        let archive_revision = None;
        #[cfg(windows)]
        let multi_volume = pin.as_ref().is_some_and(engine::ReviewedInput::is_multi_volume);
        #[cfg(not(windows))]
        let multi_volume = false;
        let hint = std::sync::Arc::new(std::sync::atomic::AtomicBool::new(false));
        if r.capture_revision { r.options.legacy_names = Some(hint.clone()); }
        let legacy_names = || hint.load(std::sync::atomic::Ordering::Relaxed);
        let header_encrypted = r.detect_header_encryption.then_some(false);
        if r.detect_header_encryption && r.options.password.is_some() {
            let mut no_password = r.options.clone();
            no_password.password = None;
            match engine::browse::list(&r.path, &no_password, multi_volume, true) {
                Ok((entries, details)) => return Ok(OperationResponse::Listing { entries, details, header_encrypted, archive_revision, multi_volume, legacy_names: legacy_names() }),
                Err(error) => {
                    let error_lower = error.to_ascii_lowercase();
                    if !["password", "encrypted archive"].iter().any(|term| error_lower.contains(term)) {
                        return Err(error);
                    }
                }
            }
            let (entries, details) = engine::browse::list(&r.path, &r.options, multi_volume, true)?;
            return Ok(OperationResponse::Listing { entries, details, header_encrypted: Some(true), archive_revision, multi_volume, legacy_names: legacy_names() });
        }
        let (entries, details) = engine::browse::list(&r.path, &r.options, multi_volume, true)?;
        return Ok(OperationResponse::Listing { entries, details, header_encrypted, archive_revision, multi_volume, legacy_names: legacy_names() });
    }
    #[cfg(windows)]
    let atime=if r.options.preserve_input_atime && matches!(r.operation.as_str(),"add"|"archive-add"|"archive-move"|"create") {
        let report=std::sync::Arc::new(std::sync::Mutex::new(crate::source_access::Report::default()));r.options.input_atime_report=Some(report.clone());Some(report)
    }else{None};
    if r.operation == "archive-properties"
        || (r.operation == "extract" && r.smart)
    {
        if let Some(options)=with_name_codepage(&r.path,&r.options) { r.options=options; }
    }
    #[cfg(windows)]
    let _reviewed_read = if matches!(r.operation.as_str(), "extract" | "archive-export" | "preview" | "test" | "archive-properties" | "salvage-zip" | "comment-get" | "repair") {
        let (path, revision) = match &r.source_archive {
            Some(source) if r.operation == "archive-export" => (&source.path, &r.options.reviewed_source),
            _ => (&r.path, &r.options.reviewed_archive),
        };
        engine::ReviewedInput::checked(std::path::Path::new(path), revision.as_deref(), &r.options.control.clone().unwrap_or_default())?
    } else { None };
    #[cfg(windows)]
    let skip_pin = if r.capture_revision && r.operation == "extract" && r.options.overwrite == "skip" && _reviewed_read.is_none() {
        Some(engine::ReviewedInput::capture(std::path::Path::new(&r.path), &r.options.control.clone().unwrap_or_default())?)
    } else { None };
    #[cfg(windows)]
    let receipt_revision = if r.capture_revision && r.operation == "extract" && r.options.overwrite == "skip" {
        skip_pin.as_ref().or(_reviewed_read.as_ref()).map(engine::ReviewedInput::revision)
    } else if matches!(r.operation.as_str(), "test" | "archive-properties") {
        // Borrow the exact token across execute_json. Never recompute it by
        // reopening a path after the reviewed read has completed.
        _reviewed_read.as_ref().map(engine::ReviewedInput::revision)
    } else { None };
    let explain_volumes=(r.operation == "extract" && r.smart).then(|| r.path.clone());
    let outcomes = if r.operation == "extract" && matches!(r.options.overwrite.as_str(), "rename" | "skip") {
        let outcomes = std::sync::Arc::new(engine::ExtractionOutcomes::default());
        r.options.extraction_outcomes = Some(outcomes.clone());
        Some(outcomes)
    } else { None };
    let mut result=execute_json(r, restricted).map_err(|error| match &explain_volumes {
        Some(path) => crate::volume_set::explain(path, error),
        None => error,
    })?;
    #[cfg(windows)]
    if let Some(report)=atime{let report=report.lock().unwrap_or_else(|e|e.into_inner());result["input_atime"]=serde_json::to_value(&*report).map_err(|e|e.to_string())?;result["input_atime"]["summary"]=report.summary().into();}
    if let Some(outcomes) = outcomes { outcomes.append_to(&mut result); }
    #[cfg(windows)]
    if let Some(revision) = receipt_revision { result["archive_revision"] = json!(revision); }
    Ok(OperationResponse::Json(result))
}

fn execute_json(mut r: Request, restricted: bool) -> Result<Value, String> {
    match r.operation.as_str() {
        "benchmark" => serde_json::to_value(engine::benchmark::execute(r.benchmark.unwrap_or_default(), &r.options)?).map_err(|e|e.to_string()),
        "archive-properties" => Ok(json!(engine::archive_properties::read(&r.path, &r.options)?)),
        #[cfg(windows)]
        "fs-streams" => Ok(serde_json::to_value(engine::file_workspace::list_streams(&r.path)?).map_err(|e|e.to_string())?),
        #[cfg(windows)]
        "fs-export-streams" => Ok(serde_json::to_value(engine::file_workspace::export_streams(&r.path,r.stream_revision.as_deref().ok_or("请刷新附加数据流后重试")?,&r.stream_exports,&r.dest,&r.options)?).map_err(|e|e.to_string())?),
        #[cfg(windows)]
        "fs-list" => Ok(serde_json::to_value(engine::file_workspace::browse(&r.path)?).map_err(|e|e.to_string())?),
        #[cfg(windows)]
        "fs-create-file" | "fs-create-directory" => Ok(serde_json::to_value(engine::file_workspace::create_item(&r.path,&r.name,r.operation=="fs-create-directory",&r.options)?).map_err(|e|e.to_string())?),
        #[cfg(windows)]
        "fs-create-link" => {
            let kind=r.link_kind.ok_or("请选择链接类型")?;
            let target=if kind==engine::file_workspace::LinkKind::Wsl{
                if !r.path.is_empty(){return Err("WSL 目标请使用独立的 wsl_target 字段".into());}
                r.wsl_target.as_deref().ok_or("请输入 WSL 目标路径")?
            }else{if r.wsl_target.is_some(){return Err("只有 WSL 链接接受 wsl_target".into());}&r.path};
            Ok(serde_json::to_value(engine::file_workspace::create_link(target,&r.dest,&r.name,kind,&r.options)?).map_err(|e|e.to_string())?)
        },
        #[cfg(windows)]
        "fs-inspect-link"=>Ok(serde_json::to_value(engine::file_workspace::inspect_link(&r.path,&r.options)?).map_err(|e|e.to_string())?),
        #[cfg(windows)]
        "fs-edit-link"|"fs-clear-link-data"=>{
            if r.link_kind.is_some()||r.wsl_target.is_some(){return Err("已有链接操作由原始链接类型决定，请先重新读取链接".into());}
            let receipt=r.link_receipt.as_ref().ok_or("请先读取链接并提供原始链接凭据")?;
            let target=if r.operation=="fs-edit-link"{Some(r.link_target.as_deref().filter(|s|!s.is_empty()).ok_or("目标不能为空；如需清除，请使用独立的清除链接数据操作")?)}else{
                if r.link_target.is_some(){return Err("清除链接数据操作不接受目标路径".into());}None
            };
            Ok(serde_json::to_value(engine::file_workspace::edit_link(&r.path,receipt,target,&r.options)?).map_err(|e|e.to_string())?)
        },
        #[cfg(windows)]
        "fs-copy" | "fs-move" => Ok(serde_json::to_value(engine::file_workspace::transfer(&r.inputs, &r.dest, r.operation == "fs-move", &r.options)?).map_err(|e|e.to_string())?),
        "capabilities" => {
            if restricted {
                let mut caps = engine::capabilities();
                caps.read_formats.clear(); caps.write_formats.clear();
                caps.limitations = vec!["Archive handlers and codecs are controlled by the NanaZip machine policy. The bundled official engine checks the actual format and nested methods.".into()];
                return Ok(json!({"engine":caps, "services":["password_vault","image_preview","file_checksums","shell_menu"], "machine_format_policy":true, "schema_version":1}));
            }
            let mut caps=engine::capabilities(); caps.write_formats.push("iso (Windows IMAPI2FS)".into());
            caps.read_formats.extend(["egg","alz","ace","asar","br","lz4","aes","lz","uu","uue","xxe","pma","zpaq","daa","isz"].map(str::to_string));
            caps.write_formats.push("lzh (LH7)".into());
            caps.write_formats.extend(["brotli", "lz4", "lz5", "lizard", "zstd"].map(str::to_string));
            caps.read_formats.extend(["brotli", "lz5", "lizard"].map(str::to_string));
            caps.limitations.push("Standalone raw streams contain one regular file and do not support passwords, splitting or archive-specific options; unknown decoded lengths are reported explicitly until extraction".into());
            caps.limitations.push("Raw-stream integrity checks depend on the format; ordinary Brotli has no content checksum, so valid bit changes cannot always be detected".into());
            caps.limitations.retain(|s|!s.contains("ALZ/EGG"));
            caps.limitations.push("RAR creation and some ZIPX codecs are unsupported; LZH writing supports LH7 without passwords/splitting".into());
            caps.limitations.push("ACE adapter has bounded member/total sizes; not every historical ACE variant is validated".into());
            caps.limitations.push("EGG/ALZ adapters are bounded to 100000 entries and 8 GiB total decoded data; ALZ cancellation is checked during decode IO".into());
            caps.limitations.push("Not all historical format variants are covered; ZIP repair is bounded salvage, not guaranteed full recovery".into());
            Ok(json!({"engine":caps,"services":["zip_repair","password_vault","image_preview","file_checksums","shell_menu"],"schema_version":1}))
        },
        "test" => { test_archive(&r.path, &r.options)?; Ok(json!({"valid":true})) },
        "extract" => {
            #[cfg(windows)]
            if let Some(reviewed) = &r.options.reviewed_conflicts {
                let current = engine::operation_preview::conflicts(&r.path, &r.dest, r.smart, &r.options)?;
                if &current.revision != reviewed { return Err(engine::operation_preview::STALE_CONFLICTS.into()); }
                if r.options.overwrite == "overwrite" {
                    r.options.verified_replacements = Some(std::sync::Arc::new(current.replacements));
                }
                r.options.publication_conflicts = Some(current.destination_revision);
            }
            if r.dest.is_empty() { return Err("extraction destination required".into()); }
            #[cfg(windows)]
            if r.require_new_folder {
                if r.smart || !r.options.selected.is_empty() || r.options.overwrite != "error"
                    || r.options.reviewed_archive.as_deref().is_none_or(str::is_empty) {
                    return Err("请重新打开压缩包，选择新的解压文件夹".into());
                }
                return engine::browse::repack_input(&r.path, &r.dest, &r.options);
            }
            #[cfg(not(windows))]
            if r.require_new_folder { return Err("无法创建独立的解压文件夹".into()); }
            let projection = r.allow_unencrypted_projection && r.options.password.is_none();
            if r.smart {
                let archive = std::path::Path::new(&r.path);
                // A complete 7z can use the extraction manifest to plan the
                // layout too. Keep split inputs and misleading names on the
                // general dispatcher, with the same source pinned through use.
                let seven_zip = if archive.extension().is_some_and(|ext| ext.eq_ignore_ascii_case("7z")) {
                    std::path::absolute(archive).ok()
                        .and_then(|path| crate::engine_stream::pin(&path).ok())
                        .filter(|pin| engine::standalone_7z_source(pin).unwrap_or(false))
                } else { None };
                let (files, layout) = if (seven_zip.is_some() || (!r.options.selected.is_empty() && engine::compound_tar(&r.path))
                    || archive.extension().is_some_and(|extension| extension.eq_ignore_ascii_case("zip") || extension.eq_ignore_ascii_case("rar")))
                    && archive.is_file()
                    && (restricted || crate::installer::recognize(&r.path)?.is_none())
                {
                    engine::extract_smart_engine(&r.path, &r.dest, &r.options, projection)?
                } else { engine::with_zip_source(&r.path, &r.options, |source| {
                    let mut options = r.options.clone();
                    let password_evidence = options.extraction_password_use.take();
                    let entries = list_archive(source, &options)?;
                    let layout = crate::smart_extract::layout(&r.path, &r.dest, &entries, &options)?;
                    options.extraction_password_use = password_evidence;
                    if options.zone_identifier.is_none() {
                        options.zone_identifier = Some(crate::motw::archive_context(std::path::Path::new(&r.path))?);
                    }
                    let files = extract_archive_inner(source, &layout.directory, &options, false, projection)?;
                    Ok((files, layout))
                })? };
                let mut result = json!({"files":files,"destination":layout.directory});
                if let Some(directory) = layout.retained_directory {
                    result["output_directory"] = json!(directory);
                }
                return Ok(result);
            }
            let count = extract_archive_inner(&r.path, &r.dest, &r.options, false, projection)?;
            Ok(json!({"files": count, "destination": r.dest}))
        },
        "create" => {
            let format = if r.format.is_empty() { infer_format(&r.path)? } else { r.format.as_str() };
            if r.options.preserve_input_atime && !matches!(format,"zip"|"7z"|"sfx"){return Err("此格式尚未覆盖输入访问时间保护，未创建输出".into());}
            engine::compression_times::validate(format, &r.options)?;
            engine::compression_parameters::switches(format, &r.options)?;
            if matches!(format, "lzh"|"iso") && !r.options.input_aliases.is_empty() {
                return Err("此格式不能修改包内名称，请选择分别压缩。".into());
            }
            if format=="lzh" {return Ok(json!({"outputs":crate::legacy::create_lzh(&r.path,&r.inputs,&r.options)?}));}
            if format=="iso" {
                if r.options.password.is_some() || r.options.volume_bytes.is_some() { return Err("ISO creation does not support passwords or splitting".into()); }
                return Ok(json!({"outputs":[services::create_iso_with_control(&r.inputs,&r.path,&engine::control(&r.options))?]}));
            }
            Ok(json!({"outputs": engine::create(&r.path, &r.inputs, format, &r.options)?}))
        },
        #[cfg(windows)]
        "archive-export" => {
            let source = r.source_archive.as_ref().ok_or("缺少源压缩包参数")?;
            Ok(serde_json::to_value(engine::archive_export_local::copy(&r.path,source,&r.dest,&r.options)?).map_err(|e|e.to_string())?)
        },
        "add" | "archive-add" | "archive-move" | "archive-copy" | "delete" | "rename" => {
            if !restricted && (crate::installer::recognize(&r.path)?.is_some() || crate::korean::is_supported(&r.path) || crate::legacy::is_supported(&r.path) || crate::stream_formats::is_supported(&r.path) || crate::envelopes::is_supported(&r.path) || crate::rare::supports(&r.path)) {
                return Err("this archive type is read-only; extract its files and create a new archive".into());
            }
            if r.operation == "archive-copy" {
                #[cfg(windows)]
                {
                    let source = r.source_archive.as_ref().ok_or("缺少源压缩包参数")?;
                    let outcome = engine::archive_export::copy_with_report(source, &r.path, &r.dest, &r.options)?;
                    return Ok(workspace_update_receipt(&r.path, outcome));
                }
                #[cfg(not(windows))]
                return Err("文件管理复制仅支持 Windows".into());
            } else if r.operation == "archive-move" {
                #[cfg(windows)]
                return serde_json::to_value(engine::archive_move(&r.path,&r.inputs,&r.dest,&r.options)?).map_err(|e|e.to_string());
                #[cfg(not(windows))]
                return Err("文件管理移动仅支持 Windows".into());
            } else if r.operation == "archive-add" {
                #[cfg(windows)]
                {
                    let outcome = engine::archive_add_with_report(&r.path, &r.inputs, &r.dest, &r.options)?;
                    return Ok(workspace_update_receipt(&r.path, outcome));
                }
                #[cfg(not(windows))]
                return Err("文件管理添加仅支持 Windows".into());
            } else if r.operation == "add" && !r.dest.is_empty() {
                #[cfg(windows)]
                engine::update_in_folder(&r.path, &r.inputs, &r.dest, &r.options)?;
                #[cfg(not(windows))]
                return Err("指定压缩包内的目标目录仅支持 Windows".into());
            } else {
                engine::update(&r.path, &r.operation, &r.inputs, &r.options)?;
            }
            Ok(json!({"updated":r.path}))
        },
        "preview" => {
            let bytes = preview_archive(&r.path, &r.name, &r.options)?;
            let mime = image_type(&bytes).ok_or("preview supports PNG, JPEG, GIF, WebP, BMP and AVIF images only")?;
            Ok(json!({"name":r.name,"mime":mime,"data_url": format!("data:{mime};base64,{}", base64(&bytes))}))
        },
        #[cfg(windows)]
        "file-split" => engine::file_parts::split(&r.path, &r.dest, r.max_bytes.ok_or("请填写分块大小")?, &r.options),
        #[cfg(windows)]
        "file-combine" => engine::file_parts::combine(&r.path, &r.dest, r.max_bytes, &r.options),
        #[cfg(nana_selected_worker)]
        "salvage-zip" => Ok(json!({
            "verified_selection": engine::salvage_zip(&r.path, &r.dest, &r.options)?,
            "archive_verified": false, "directory": r.dest
        })),
        #[cfg(windows)]
        "repair-rar" => engine::rar_repair::repair(&r.path, &r.dest, &r.options),
        "repair" => Ok(json!(services::repair_zip_controlled(
            &r.path, &r.dest, r.max_bytes.unwrap_or(512 * 1024 * 1024),
            r.options.password.as_deref(), r.options.codepage,
            &r.options.control.clone().unwrap_or_default(),
        )?)),
        "checksum-files" => crate::checksum::checksum_files(&r.inputs, &r.hashes, &r.options),
        "checksum-manifest" => crate::checksum::verify_manifest(&r.path, &r.dest, &r.options),
        "checksum" => crate::checksum::checksum_selected(&r.path, &r.hashes, &r.options),
        "checksum-algorithms" => Ok(json!({"algorithms": crate::checksum::algorithms(&r.options)?})),
        "comment-get" => {
            let (comment, keep_utf8) =
                crate::archive_comment::get_with_codepage(&r.path, r.options.codepage)?;
            Ok(json!({"comment":comment, "keep_utf8":keep_utf8}))
        }
        "comment-set" => {crate::archive_comment::set(&r.path,&r.name,&r.options)?;Ok(json!({"updated":r.path}))},
        "vault-list" => Ok(json!(services::Vault::open(vault_path()?)?.list()?)),
        "vault-put" => {
            let password = r.options.password.as_deref().ok_or("password required")?;
            services::Vault::open(vault_path()?)?.put(&r.name, &r.label, password)?;
            Ok(json!({"saved":r.name}))
        },
        "vault-delete" => { services::Vault::open(vault_path()?)?.remove(&r.name)?; Ok(json!({"removed":r.name})) },
        "shell-enable" | "shell-disable" => {
            services::shell_menu(r.operation == "shell-enable", &r.path)?;
            Ok(json!({"enabled":r.operation == "shell-enable"}))
        },
        _ => Err(format!("unknown operation {}", r.operation)),
    }
}

#[cfg(windows)]
fn workspace_update_receipt(path: &str, outcome: engine::WorkspaceUpdate) -> Value {
    let engine::WorkspaceUpdate { written, skipped } = outcome;
    if skipped == 0 {
        return json!({"updated": path});
    }
    // Older clients use updated to identify the target even for a no-op.
    // Only target_committed confirms whether this request changed it.
    let summary = if written == 0 {
        format!("已跳过 {skipped} 个同名项目，压缩包未修改。")
    } else {
        format!("已写入 {written} 项，跳过 {skipped} 个同名项目。")
    };
    json!({
        "updated": path, "target_committed": written != 0,
        "written": written, "skipped": skipped, "partial": true, "summary": summary
    })
}

fn infer_format(path: &str) -> Result<&str, String> {
    let lower = path.to_ascii_lowercase();
    if lower.ends_with(".tar.gz") { return Ok("tgz"); }
    if lower.ends_with(".tar.bz2") { return Ok("tbz2"); }
    if lower.ends_with(".tar.xz") { return Ok("txz"); }
    if lower.ends_with(".tar.zst") || lower.ends_with(".tar.zstd") { return Ok("tzst"); }
    match std::path::Path::new(&lower).extension().and_then(|v| v.to_str()) {
        Some("zip") => Ok("zip"), Some("7z") => Ok("7z"), Some("tar") => Ok("tar"),
        Some("gz") => Ok("gzip"), Some("bz2") => Ok("bzip2"), Some("xz") => Ok("xz"),
        Some("br" | "brotli") => Ok("brotli"), Some("lz4") => Ok("lz4"), Some("lz5") => Ok("lz5"),
        Some("liz" | "lizard") => Ok("lizard"), Some("zst" | "zstd") => Ok("zstd"),
        Some("lzh") | Some("lha") => Ok("lzh"), Some("wim") => Ok("wim"), Some("iso") => Ok("iso"), Some("zipx") => Ok("zipx"), Some("exe") => Ok("sfx"), Some("tgz") => Ok("tgz"), Some("tbz") | Some("tbz2") => Ok("tbz2"), Some("txz") => Ok("txz"), Some("tzst") => Ok("tzst"),
        _ => Err("specify format explicitly".into()),
    }
}
fn image_type(bytes: &[u8]) -> Option<&'static str> {
    if bytes.starts_with(b"\x89PNG\r\n\x1a\n") { Some("image/png") }
    else if bytes.starts_with(b"\xff\xd8\xff") { Some("image/jpeg") }
    else if bytes.starts_with(b"GIF87a") || bytes.starts_with(b"GIF89a") { Some("image/gif") }
    else if bytes.starts_with(b"RIFF") && bytes.get(8..12) == Some(b"WEBP") { Some("image/webp") }
    else if bytes.starts_with(b"BM") { Some("image/bmp") }
    else if bytes.get(4..12) == Some(b"ftypavif") { Some("image/avif") }
    else { None }
}
fn base64(data: &[u8]) -> String {
    const TABLE: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let mut out = String::with_capacity(data.len().div_ceil(3) * 4);
    for b in data.chunks(3) {
        let n = (b[0] as u32) << 16 | (b.get(1).copied().unwrap_or(0) as u32) << 8 | b.get(2).copied().unwrap_or(0) as u32;
        out.push(TABLE[(n >> 18) as usize] as char); out.push(TABLE[((n >> 12) & 63) as usize] as char);
        out.push(if b.len() > 1 { TABLE[((n >> 6) & 63) as usize] as char } else { '=' });
        out.push(if b.len() > 2 { TABLE[(n & 63) as usize] as char } else { '=' });
    }
    out
}

#[cfg(test)] mod tests {
    use super::*;
    #[cfg(windows)]
    #[test]
    fn workspace_skip_receipt_preserves_legacy_success_and_distinguishes_no_op() {
        let receipt = |written, skipped| {
            workspace_update_receipt("target.zip", engine::WorkspaceUpdate { written, skipped })
        };
        assert_eq!(receipt(3, 0), json!({"updated": "target.zip"}));
        for (written, committed, summary) in [
            (0, false, "已跳过 2 个同名项目，压缩包未修改。"),
            (3, true, "已写入 3 项，跳过 2 个同名项目。"),
        ] {
            assert_eq!(receipt(written, 2), json!({
                "updated": "target.zip", "written": written, "skipped": 2,
                "target_committed": committed, "summary": summary, "partial": true
            }));
        }
    }

    #[cfg(windows)]
    #[test] fn local_link_request_contract_and_no_replace(){
        let root=tempfile::tempdir().unwrap();let source=root.path().join("source");std::fs::write(&source,b"keep").unwrap();
        let base=json!({"operation":"fs-create-link","path":source,"dest":root.path(),"name":"link","link_kind":"hard","options":{"overwrite":"error"}});
        for bad in [json!("Wsl"),json!("Hard"),json!(3),json!({})] {let mut request=base.clone();request["link_kind"]=bad;assert!(serde_json::from_value::<Request>(request).is_err());}
        for field in ["path","dest","name","link_kind"] {
            let mut request=base.clone();request.as_object_mut().unwrap().remove(field);
            assert!(execute(serde_json::from_value(request).unwrap()).is_err(),"{field}");
        }
        let mut overwrite=base.clone();overwrite["options"]["overwrite"]=json!("overwrite");
        assert!(execute(serde_json::from_value(overwrite).unwrap()).is_err());assert!(!root.path().join("link").exists());
        let result=execute(serde_json::from_value(base.clone()).unwrap()).unwrap();assert_eq!(result["kind"],"hard");
        assert!(execute(serde_json::from_value(base).unwrap()).is_err());assert_eq!(std::fs::read(source).unwrap(),b"keep");
        let target=root.path().join("directory");std::fs::create_dir(&target).unwrap();std::fs::write(target.join("child"),b"junction bytes").unwrap();
        let junction=json!({"operation":"fs-create-link","path":target,"dest":root.path(),"name":"junction","link_kind":"junction","options":{"overwrite":"error"}});
        let result=execute(serde_json::from_value(junction.clone()).unwrap()).unwrap();assert_eq!(result["kind"],"junction");
        assert_eq!(std::fs::read(root.path().join("junction/child")).unwrap(),b"junction bytes");assert!(execute(serde_json::from_value(junction).unwrap()).is_err());
        std::fs::remove_dir(root.path().join("junction")).unwrap();assert_eq!(std::fs::read(target.join("child")).unwrap(),b"junction bytes");
        let wsl=json!({"operation":"fs-create-link","dest":root.path(),"name":"wsl","link_kind":"wsl","wsl_target":"../用户/target","options":{"overwrite":"error"}});
        for change in ["missing","path","cross-kind"]{
            let mut invalid=wsl.clone();match change{"missing"=>{invalid.as_object_mut().unwrap().remove("wsl_target");},"path"=>invalid["path"]=json!("C:/source"),_=>invalid["link_kind"]=json!("hard")};
            assert!(execute(serde_json::from_value(invalid).unwrap()).is_err());assert!(std::fs::symlink_metadata(root.path().join("wsl")).is_err());
        }
        let result=execute(serde_json::from_value(wsl.clone()).unwrap()).unwrap();assert_eq!(result["kind"],"wsl");assert_eq!(result["target"],"../用户/target");
        assert!(execute(serde_json::from_value(wsl).unwrap()).is_err());std::fs::remove_file(root.path().join("wsl")).unwrap();
    }
    #[cfg(windows)]
    #[test] fn existing_link_request_inspect_edit_clear_contract(){
        let root=tempfile::tempdir().unwrap();let path=root.path().join("link");let run=|v:Value|execute(serde_json::from_value(v).unwrap());
        run(json!({"operation":"fs-create-link","dest":root.path(),"name":"link","link_kind":"wsl","wsl_target":"../old"})).unwrap();
        let inspect=json!({"operation":"fs-inspect-link","path":path});let first=run(inspect.clone()).unwrap();assert_eq!(first["target"],"../old");assert_eq!(first["can_edit"],true);assert!(first["receipt"]["file_id"].is_string());
        let edit=json!({"operation":"fs-edit-link","path":path,"link_receipt":first["receipt"],"link_target":"/new/用户"});
        for field in ["link_receipt","link_target"]{let mut invalid=edit.clone();invalid.as_object_mut().unwrap().remove(field);assert!(run(invalid).is_err());}
        let mut empty=edit.clone();empty["link_target"]=json!("");assert!(run(empty).is_err());assert_eq!(run(inspect.clone()).unwrap()["receipt"],first["receipt"]);
        run(edit.clone()).unwrap();assert!(run(edit).is_err());let after=run(inspect.clone()).unwrap();assert_eq!(after["target"],"/new/用户");
        let clear=json!({"operation":"fs-clear-link-data","path":path,"link_receipt":after["receipt"]});let mut ambiguous=clear.clone();ambiguous["link_target"]=json!("");assert!(run(ambiguous).is_err());
        assert_eq!(run(clear).unwrap()["removed"],true);assert!(std::fs::symlink_metadata(&path).unwrap().is_file());assert!(run(inspect).is_err());
    }
    #[test]
    fn preserve_input_atime_unsupported_operations_fail_before_output_or_source_reads(){
        let temp=tempfile::tempdir().unwrap();let source=temp.path().join("source.txt");std::fs::write(&source,b"original").unwrap();let output=temp.path().join("not-created/archive.zip");
        for operation in ["list","test","extract","archive-copy","archive-export","delete","rename","hash"]{
            let r:Request=serde_json::from_value(json!({"operation":operation,"path":output,"dest":temp.path().join("not-created"),"inputs":[source],"options":{"preserve_input_atime":true}})).unwrap();
            let error=execute_request(r).err().unwrap();assert!(error.contains("输入访问时间保护"),"{operation}: {error}");assert!(!output.parent().unwrap().exists());assert_eq!(std::fs::read(&source).unwrap(),b"original");
        }
        let options=engine::EngineOptions{preserve_input_atime:true,..Default::default()};
        for format in ["tar","gzip","iso","lzh","zipx"]{let error=engine::create(output.to_str().unwrap(),&[source.display().to_string()],format,&options).unwrap_err();assert!(error.contains("输入访问时间保护"));assert!(!output.parent().unwrap().exists());}
        let plain=temp.path().join("ordinary.zip");engine::create(plain.to_str().unwrap(),&[source.display().to_string()],"zip",&engine::EngineOptions::default()).unwrap();assert!(plain.is_file());engine::test(plain.to_str().unwrap(),&engine::EngineOptions::default()).unwrap();
    }
    #[test]
    fn listing_response_matches_legacy_json_including_key_order() {
        let entry = engine::Entry {
            created: "2025-01-02 03:04:05Z".into(), accessed: "2026-02-03 04:05:06Z".into(),
            name: "目录/file".into(), size: u64::MAX, size_known: false, packed_size: 11,
            is_dir: false, crc: "ABCD".into(), encrypted: true, modified: "2026-01-01".into(),
            method: "LZMA2".into(), comment: "quote \" slashes \\ line\n".into(), attributes: "R".into(),
        };
        for entries in [Vec::new(), vec![entry]] {
            let legacy = json!({ "entries": &entries });
            let response = OperationResponse::Listing { entries, details: Default::default(), header_encrypted: None, archive_revision: None, multi_volume: false, legacy_names: false };
            assert_eq!(serde_json::to_vec_pretty(&response).unwrap(), serde_json::to_vec_pretty(&legacy).unwrap());
            assert_eq!(serde_json::to_vec(&response).unwrap(), serde_json::to_vec(&legacy).unwrap());
        }
    }
    #[test]
    fn mixed_zip_plaintext_scope_is_opt_in_for_both_extraction_modes() {
        use std::io::Write;
        let root = tempfile::tempdir().unwrap();
        let archive = root.path().join("mixed.zip");
        let mut writer = zip::ZipWriter::new(std::fs::File::create(&archive).unwrap());
        let options = zip::write::SimpleFileOptions::default();
        writer.start_file("public/readme.txt", options).unwrap();
        writer.write_all(b"public").unwrap();
        writer.start_file("private/secret.txt", options.with_aes_encryption(zip::AesMode::Aes256, "fixture-pass")).unwrap();
        writer.write_all(b"private").unwrap();
        writer.finish().unwrap();
        let source = std::fs::read(&archive).unwrap();
        for smart in [false, true] {
            for (scope, enabled, success) in [
                ("public/", false, false),
                ("public/", true, true),
                ("private/", true, false),
            ] {
                let target = root.path().join(format!("out-{smart}-{}-{enabled}", scope.trim_end_matches('/')));
                let result = execute(Request {
                    operation: "extract".into(),
                    path: archive.display().to_string(),
                    dest: target.display().to_string(),
                    smart,
                    allow_unencrypted_projection: enabled,
                    options: EngineOptions { selected: vec![scope.into()], ..Default::default() },
                    ..Default::default()
                });
                if success {
                    let result = result.unwrap();
                    let output = std::path::Path::new(result["destination"].as_str().unwrap());
                    assert_eq!(std::fs::read(output.join("public/readme.txt")).unwrap(), b"public");
                    assert!(!output.join("private").exists());
                } else {
                    assert!(result.unwrap_err().to_ascii_lowercase().contains("password"));
                    assert!(!target.join("public/readme.txt").exists());
                }
            }
        }
        assert_eq!(std::fs::read(&archive).unwrap(), source);
    }
    #[test]
    fn extraction_password_evidence_requires_encrypted_output_or_authenticated_headers() {
        use std::{io::Write, sync::Arc};
        let root = tempfile::tempdir().unwrap();
        let archive = root.path().join("mixed.zip");
        let mut writer = zip::ZipWriter::new(std::fs::File::create(&archive).unwrap());
        let options = zip::write::SimpleFileOptions::default();
        writer.start_file("public.txt", options).unwrap();
        writer.write_all(b"public").unwrap();
        writer.start_file("secret.txt", options.with_aes_encryption(zip::AesMode::Aes256, "fixture-pass")).unwrap();
        writer.write_all(b"secret").unwrap();
        writer.finish().unwrap();
        for mode in ["full", "smart", "selected", "public", "skip-encrypted", "skip-public", "wrong", "cancel"] {
            let dest = root.path().join(mode);
            std::fs::create_dir(&dest).unwrap();
            if mode == "skip-encrypted" || mode == "skip-public" {
                let name = if mode == "skip-encrypted" { "secret.txt" } else { "public.txt" };
                std::fs::write(dest.join(name), b"existing").unwrap();
            }
            let evidence = Arc::new(engine::ExtractionPasswordUse::default());
            let control = engine::JobControl::new();
            if mode == "cancel" {
                control.cancel();
            }
            let result = execute(Request {
                operation: "extract".into(),
                path: archive.display().to_string(),
                dest: dest.display().to_string(),
                smart: mode == "smart",
                allow_unencrypted_projection: mode == "public",
                options: EngineOptions {
                    password: Some(if mode == "wrong" { "bad" } else { "fixture-pass" }.into()),
                    overwrite: if mode.starts_with("skip-") { "skip" } else { "error" }.into(),
                    selected: match mode {
                        "selected" => vec!["secret.txt".into()],
                        "public" => vec!["public.txt".into()],
                        _ => vec![],
                    },
                    control: Some(control),
                    extraction_password_use: Some(evidence.clone()),
                    ..Default::default()
                },
                ..Default::default()
            });
            if matches!(mode, "wrong" | "cancel") {
                assert!(result.is_err(), "{mode}");
            } else {
                let count = result.unwrap_or_else(|error| panic!("{mode}: {error}"))["files"].as_u64().unwrap() as usize;
                assert_eq!(evidence.verified(count), matches!(mode, "full" | "smart" | "selected" | "skip-public"), "{mode}");
            }
        }

        let source = root.path().join("payload.txt");
        std::fs::write(&source, b"one file").unwrap();
        let empty = root.path().join("empty.txt");
        std::fs::write(&empty, []).unwrap();
        for (name, source, encrypted, header_only) in [
            ("plain.7z", &source, false, false),
            ("headers.7z", &source, true, false),
            ("header-only.7z", &empty, true, true),
        ] {
            let archive = root.path().join(name);
            let path = archive.to_str().unwrap();
            engine::create(path, &[source.display().to_string()], "7z", &EngineOptions {
                password: encrypted.then(|| "fixture-pass".into()),
                header_encryption: encrypted.then_some(true),
                ..Default::default()
            }).unwrap();
            if header_only {
                let entries = list_archive(path, &EngineOptions {
                    password: Some("fixture-pass".into()),
                    ..Default::default()
                }).unwrap();
                assert_eq!(entries.len(), 1);
                assert!(!entries[0].encrypted);
            }
            let evidence = Arc::new(engine::ExtractionPasswordUse::default());
            let count = extract_archive(path, root.path().join(format!("out-{name}")).to_str().unwrap(), &EngineOptions {
                password: Some("fixture-pass".into()),
                extraction_password_use: Some(evidence.clone()),
                ..Default::default()
            }).unwrap();
            assert_eq!(evidence.verified(count), encrypted);
        }
    }
    #[test]
    fn listing_distinguishes_encrypted_directory_from_supplied_password() {
        let root = tempfile::tempdir().unwrap();
        let source = root.path().join("payload.txt");
        std::fs::write(&source, b"data").unwrap();
        for (archive_name, encrypted) in [("plain.zip", false), ("locked.7z", true)] {
            let archive = root.path().join(archive_name);
            let path = archive.display().to_string();
            let password = Some("fixture-pass".to_string());
            let create_options = EngineOptions {
                password: if encrypted { password.clone() } else { None },
                header_encryption: encrypted.then_some(true),
                ..Default::default()
            };
            engine::create(&path, &[source.display().to_string()], if encrypted { "7z" } else { "zip" }, &create_options).unwrap();
            let result = execute(Request {
                operation: "list".into(),
                path,
                detect_header_encryption: true,
                options: EngineOptions { password, ..Default::default() },
                ..Default::default()
            }).unwrap();
            assert_eq!(result["header_encrypted"], encrypted);
            assert_eq!(result["entries"][0]["name"], "payload.txt");
        }
    }
    #[test]
    fn create_rejects_unsupported_time_options_before_format_dispatch() {
        for format in ["iso", "lzh", "gzip", "zipx"] {
            let request: Request = serde_json::from_value(json!({
                "operation":"create", "path":"unused-output", "format":format,
                "inputs":[], "options":{"store_ctime":true}
            })).unwrap();
            let error=execute_json(request,false).unwrap_err();
            assert!(error.contains("时间保存选项"), "{format}: {error}");
        }
    }
    #[test] fn base64_padding() { assert_eq!(base64(b"f"), "Zg=="); assert_eq!(base64(b"fo"), "Zm8="); assert_eq!(base64(b"foo"), "Zm9v"); }
    #[test] fn preview_rejects_active_content() { assert!(image_type(b"<svg onload=alert(1)>").is_none()); assert!(image_type(b"<html>").is_none()); }
}
