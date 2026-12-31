//! Construct explicit, revision-bound requests for the two-location workspace.
//! Rendering, dialogs and task execution intentionally live outside this module.
use crate::{Browser, LocalBrowser};
use qzip_core::{
    engine::{
        archive_export::Source,
        file_workspace::{
            review_targets, LinkKind, LinkReceipt, ReviewSource, ReviewedTargets, StreamExportItem,
            StreamInventory,
        },
    },
    extract::relative_path,
    operations::Request,
};
use serde::Deserialize;
use serde_json::Value;
use std::{collections::HashSet, sync::Arc};

/// Borrow session-only credentials. Never include them in diagnostics, window
/// titles, history, or saved preferences.
#[derive(Clone, Copy)]
pub enum Endpoint<'a> {
    Local(&'a LocalBrowser),
    Archive {
        browser: &'a Browser,
        path: &'a str,
        password: Option<&'a str>,
        codepage: Option<u32>,
        revision: Option<&'a str>,
        editable: bool,
    },
}

impl Endpoint<'_> {
    fn validate(&self, target: bool) -> Result<(), String> {
        match self {
            Self::Local(view) => {
                if view.failed() {
                    return Err("文件夹不可用，请刷新后重试。".into());
                }
                if view.path().is_empty() {
                    return Err(if target {
                        "请选择目标文件夹。"
                    } else {
                        "请先进入源文件夹。"
                    }
                    .into());
                }
                if !target && view.selection_len() == 0 {
                    return Err("请先选择源项目。".into());
                }
            }
            Self::Archive {
                browser,
                path,
                codepage,
                revision,
                editable,
                ..
            } => {
                if path.is_empty() {
                    return Err("请先打开压缩包。".into());
                }
                if codepage.is_some_and(|cp| !(1..=65535).contains(&cp)) {
                    return Err("文件名编码必须是有效的编码页编号，留空则自动识别。".into());
                }
                if revision.is_none_or(str::is_empty) {
                    return Err("无法确认压缩包版本，请刷新后重试。".into());
                }
                if target && !editable {
                    return Err("目标压缩包只读，请选择可编辑的压缩包或文件夹。".into());
                }
                browser.check_paths()?;
                if !target && browser.selection_len() == 0 {
                    return Err("请先选择源项目。".into());
                }
            }
        }
        Ok(())
    }
}

/// Check the two locations before asking for move/replace confirmation.
/// This only examines cached state, even when the whole archive is selected.
/// The worker calls it again and validates individual selected rows in transfer.
pub fn transfer_operation(
    source: Endpoint<'_>,
    target: Endpoint<'_>,
    moving: bool,
    overwrite: &str,
) -> Result<&'static str, String> {
    if !matches!(overwrite, "error" | "overwrite" | "rename" | "skip") {
        return Err("请重新选择同名处理方式。".into());
    }
    source.validate(false)?;
    target.validate(true)?;
    match (source, target, moving) {
        (Endpoint::Local(_), Endpoint::Local(_), false) => Ok("fs-copy"),
        (Endpoint::Local(_), Endpoint::Local(_), true) => Ok("fs-move"),
        (Endpoint::Local(_), Endpoint::Archive { .. }, false) => Ok("archive-add"),
        (Endpoint::Local(_), Endpoint::Archive { .. }, true) => Ok("archive-move"),
        (Endpoint::Archive { .. }, _, true) => {
            Err("暂不支持移动压缩包内的源项目，请使用复制。".into())
        }
        (Endpoint::Archive { .. }, Endpoint::Local(_), false) => Ok("archive-export"),
        (Endpoint::Archive { .. }, Endpoint::Archive { .. }, false) => Ok("archive-copy"),
    }
}

pub fn transfer(
    source: Endpoint<'_>,
    target: Endpoint<'_>,
    moving: bool,
    overwrite: &str,
    preserve_input_atime: bool,
) -> Result<Request, String> {
    let operation = transfer_operation(source, target, moving, overwrite)?;
    let mut request = Request {
        operation: operation.into(),
        ..Default::default()
    };
    request.options.overwrite = overwrite.into();
    if matches!(operation, "archive-add" | "archive-move") {
        request.options.preserve_input_atime = preserve_input_atime;
    }
    match source {
        Endpoint::Local(view) => request.inputs = view.selected_paths(),
        Endpoint::Archive {
            browser,
            path,
            password,
            codepage,
            revision,
            ..
        } => {
            let folder = browser.folder();
            let mut selected = Vec::with_capacity(browser.selection_len());
            for i in browser.selected_indices() {
                let row = browser.row(i).ok_or("选中项目已变化，请刷新后重试。")?;
                let direct = row
                    .name
                    .strip_prefix(folder)
                    .is_some_and(|tail| tail.trim_end_matches('/') == row.leaf);
                if !direct {
                    return Err("只能复制当前源目录直接显示的项目，请先定位到所在目录。".into());
                }
                // Keep explicit file names byte-for-byte. Implicit folders
                // are carried as a canonical prefix with a trailing slash.
                selected.push(match row.entry {
                    Some(entry) if !row.is_dir => entry.name.clone(),
                    _ => row.name.to_owned(),
                });
            }
            request.path = path.into();
            request.options.reviewed_source = revision.map(str::to_owned);
            request.source_archive = Some(Source {
                path: path.into(),
                folder: folder.into(),
                selected,
                codepage,
                password: password.filter(|v| !v.is_empty()).map(str::to_owned),
            });
        }
    }
    match target {
        Endpoint::Local(view) => request.dest = view.path().into(),
        Endpoint::Archive {
            browser,
            path,
            password,
            codepage,
            revision,
            ..
        } => {
            request.path = path.into();
            request.dest = browser.folder().into();
            request.options.reviewed_archive = revision.map(str::to_owned);
            request.options.password = password.filter(|v| !v.is_empty()).map(str::to_owned);
            request.options.codepage = codepage;
        }
    }
    Ok(request)
}

const STALE_TARGETS: &str = "目标位置已发生变化，未执行操作。请刷新后重新确认。";

fn local_targets(
    source: Endpoint<'_>,
    target: Endpoint<'_>,
    request: &Request,
    cancelled: &impl Fn() -> bool,
) -> Result<ReviewedTargets, String> {
    let Endpoint::Local(view) = target else {
        return Err("请选择目标文件夹。".into());
    };
    let inputs = match source {
        Endpoint::Local(_) => ReviewSource::Local(&request.inputs),
        Endpoint::Archive { browser, .. } => ReviewSource::Archive(
            request.source_archive.as_ref().ok_or("缺少来源压缩包。")?,
            browser.entries(),
        ),
    };
    let review = review_targets(&request.dest, inputs, cancelled)
        .map_err(|reason| format!("无法确认同名目标，未执行操作。{reason}"))?;
    if !review.matches_listing(view.revision(), view.loaded_rows()) {
        return Err(STALE_TARGETS.into());
    }
    Ok(review)
}

/// Run off the UI thread *before* showing the replacement confirmation.
/// Never infer consent from a fresh scan after the user presses Confirm.
pub fn review_replacements(
    source: Endpoint<'_>,
    target: Endpoint<'_>,
    moving: bool,
    cancelled: impl Fn() -> bool,
) -> Result<Arc<ReviewedTargets>, String> {
    if cancelled() {
        return Err("已取消核对。".into());
    }
    let request = transfer(source, target, moving, "overwrite", false)?;
    local_targets(source, target, &request, &cancelled).map(Arc::new)
}

/// Worker entry point. Even a no-clobber copy or archive addition must not
/// import a different local source from the one shown in the selection.
pub fn prepare_transfer(
    source: Endpoint<'_>,
    target: Endpoint<'_>,
    moving: bool,
    overwrite: &str,
    preserve_input_atime: bool,
    reviewed: Option<Arc<ReviewedTargets>>,
    cancelled: impl Fn() -> bool,
) -> Result<Request, String> {
    if cancelled() {
        return Err("已取消核对。".into());
    }
    let mut request = transfer(source, target, moving, overwrite, preserve_input_atime)?;
    let local_replacement = overwrite == "overwrite" && matches!(target, Endpoint::Local(_));
    if local_replacement != reviewed.is_some() {
        return Err("同名处理方式或目标已改变，未执行操作。请重新确认。".into());
    }
    for (endpoint, is_source) in [(source, true), (target, false)] {
        let Endpoint::Local(view) = endpoint else {
            continue;
        };
        if !is_source {
            if let Some(expected) = &reviewed {
                let now = local_targets(source, target, &request, &cancelled)?;
                if &now != expected.as_ref() {
                    return Err(STALE_TARGETS.into());
                }
                continue;
            }
            if !moving {
                continue;
            }
        }
        let role = if is_source { "来源" } else { "目标" };
        let changed = view
            .transfer_changed(is_source, &cancelled)
            .map_err(|reason| format!("无法确认{role}位置，未执行操作。{reason}"))?;
        if changed {
            return Err(format!(
                "{role}位置已发生变化，未执行操作。请刷新后重新确认。"
            ));
        }
    }
    if cancelled() {
        return Err("已取消核对。".into());
    }
    request.options.reviewed_workspace = reviewed;
    Ok(request)
}

fn leaf(name: &str) -> Result<(), String> {
    if name.contains(['/', '\\'])
        || relative_path(name).is_err()
        || name.encode_utf16().count() > 255
    {
        return Err("请输入单个有效的文件名。".into());
    }
    Ok(())
}

fn destination(path: &str) -> Result<(), String> {
    if path.trim().is_empty() {
        return Err("请选择目标文件夹。".into());
    }
    Ok(())
}

fn command(operation: &str, path: &str) -> Request {
    let mut r = Request {
        operation: operation.into(),
        path: path.into(),
        ..Default::default()
    };
    r.options.overwrite = "error".into();
    r
}

pub fn create_item(parent: &str, name: &str, directory: bool) -> Result<Request, String> {
    destination(parent)?;
    leaf(name)?;
    let mut request = command(
        if directory {
            "fs-create-directory"
        } else {
            "fs-create-file"
        },
        parent,
    );
    request.name = name.into();
    Ok(request)
}

pub fn create_link(
    target: &str,
    parent: &str,
    name: &str,
    kind: LinkKind,
) -> Result<Request, String> {
    leaf(name)?;
    destination(parent)?;
    if target.is_empty() {
        return Err("请输入目标路径。".into());
    }
    let mut request = command("fs-create-link", "");
    if kind == LinkKind::Wsl {
        request.wsl_target = Some(target.into());
    } else {
        request.path = target.into();
    }
    request.dest = parent.into();
    request.name = name.into();
    request.link_kind = Some(kind);
    Ok(request)
}

pub fn inspect_link(path: &str) -> Result<Request, String> {
    if path.is_empty() {
        return Err("请选择要查看的链接。".into());
    }
    Ok(command("fs-inspect-link", path))
}

#[derive(Clone, Deserialize)]
pub struct ReviewedLink {
    pub path: String,
    pub kind: LinkKind,
    pub target: String,
    pub print_target: String,
    pub relative: bool,
    pub can_edit: bool,
    pub edit_reason: Option<String>,
    pub receipt: LinkReceipt,
}

pub enum LinkChange<'a> {
    Update(&'a str),
    ClearConfirmed,
}

pub fn edit_link(link: &ReviewedLink, change: LinkChange<'_>) -> Result<Request, String> {
    if !link.can_edit {
        return Err(link
            .edit_reason
            .clone()
            .unwrap_or_else(|| "此链接只支持查看。".into()));
    }
    if link.path.is_empty()
        || link.receipt.volume.is_empty()
        || link.receipt.file_id.is_empty()
        || link.receipt.tag.is_empty()
        || link.receipt.reparse_sha256.is_empty()
    {
        return Err("请重新读取链接，再进行修改。".into());
    }
    let mut request = match change {
        LinkChange::Update("") => {
            return Err("目标不能为空。如需清除，请使用“清除链接数据”。".into())
        }
        LinkChange::Update(target) => {
            let mut r = command("fs-edit-link", &link.path);
            r.link_target = Some(target.into());
            r
        }
        LinkChange::ClearConfirmed => command("fs-clear-link-data", &link.path),
    };
    request.link_receipt = Some(link.receipt.clone());
    Ok(request)
}

/// Export only entries of this exact inventory into ordinary, new files.
/// The engine re-reads identities, names, sizes and the complete revision.
pub fn export_streams(
    inventory: &StreamInventory,
    dest: &str,
    mappings: &[(usize, String)],
) -> Result<Request, String> {
    destination(dest)?;
    if inventory.path.is_empty() || inventory.revision.is_empty() {
        return Err("请重新读取附加数据流后重试。".into());
    }
    if !(1..=4096).contains(&mappings.len()) {
        return Err("请选择 1–4096 个附加数据流。".into());
    }
    let mut inputs = HashSet::new();
    let mut outputs = HashSet::new();
    let mut request = command("fs-export-streams", &inventory.path);
    request.stream_revision = Some(inventory.revision.clone());
    request.dest = dest.into();
    for (i, name) in mappings {
        let entry = inventory
            .streams
            .get(*i)
            .ok_or("所选数据流已变化，请刷新后重试。")?;
        if !inputs.insert(i) {
            return Err("请勿重复选择同一数据流。".into());
        }
        leaf(name)?;
        if !outputs.insert(name.to_uppercase()) {
            return Err(format!("多个数据流映射到同一文件名，请修改后重试。{name}"));
        }
        request.stream_exports.push(StreamExportItem {
            name: entry.name.clone(),
            size: entry.size,
            output_name: name.clone(),
        });
    }
    Ok(request)
}

pub fn same_directory(a: &str, b: &str) -> bool {
    fn key(path: &str) -> String {
        let value = path.replace('\\', "/").to_lowercase();
        let trimmed = value.trim_end_matches('/');
        if trimmed.len() == 2 && trimmed.ends_with(':') && value.ends_with('/') {
            format!("{trimmed}/")
        } else {
            trimmed.to_owned()
        }
    }
    key(a) == key(b)
}

fn array(value: &Value) -> &[Value] {
    value.as_array().map_or(&[], Vec::as_slice)
}

/// A retained root may contain only the children that did not move.
fn retained_message(result: &Value) -> Option<String> {
    let count = array(&result["retained_sources"]).len();
    (count != 0).then(|| {
        let moved = result["moved"].as_u64().unwrap_or_default();
        format!("已移动 {moved} 项，{count} 个源项目仍保留全部或部分内容。")
    })
}

fn metadata_message(result: &Value) -> Option<String> {
    let count = array(&result["metadata_not_merged"]).len();
    (count != 0).then(|| format!("{count} 个文件夹的附加数据未合并，请核对来源和目标。"))
}

/// The short status line shares the detailed receipt's most important warning.
pub fn local_transfer_warning(result: &Value) -> Option<String> {
    retained_message(result).or_else(|| metadata_message(result))
}

/// Only consistent add/copy receipts identify skipped archive writes.
/// Local transfers and archive moves have separate evidence of completion.
pub fn skipped_archive_update(result: &Value) -> Option<(u64, &str)> {
    let written = result["written"].as_u64()?;
    let summary = result["summary"].as_str().filter(|s| !s.is_empty())?;
    (result["skipped"].as_u64()? > 0
        && result["target_committed"].as_bool()? == (written != 0)
        && !result["updated"].as_str()?.is_empty()
        && result["partial"] == true
        && result["cancelled"] != true
        && result["publish_error"].is_null()
        && result["errors"].is_null()
        && result["retained_sources"].is_null()
        && result["metadata_not_merged"].is_null())
    .then_some((written, summary))
}

/// Surface retained and uncertain sources even when the engine returned a
/// successful target commit. Preserve task errors separately in the caller.
pub fn transfer_notice(result: &Value) -> String {
    transfer_feedback(result).0
}

/// Return the receipt text and whether the outcome needs attention. A fully
/// successful move summary also mentions zero retained and skipped sources.
pub fn transfer_feedback(result: &Value) -> (String, bool) {
    transfer_feedback_with_atime(result, None)
}

/// Prefer the shared application formatter when available. Noninteractive
/// clients still receive a warning even if the backend omitted its summary.
pub fn transfer_feedback_with_atime(result: &Value, report: Option<String>) -> (String, bool) {
    let mut notes = Vec::<String>::new();
    if let Some(summary) = result["summary"].as_str().filter(|s| !s.is_empty()) {
        notes.push(summary.into());
    }
    let summary_count = notes.len();
    let partial = result["partial"] == true || result["cancelled"] == true;
    if summary_count == 0 && partial {
        notes.push(if result["cancelled"] == true {
            "已取消后续操作，请核对来源和已产出的项目。".into()
        } else {
            "部分项目未完成，请核对来源和已产出的项目。".into()
        });
    }
    let mut retained = 0;
    for item in array(&result["items"]) {
        if !matches!(
            item["status"].as_str(),
            Some("copied_retained" | "uncertain")
        ) {
            continue;
        }
        retained += 1;
        if retained <= 5 {
            let name = item["source"]
                .as_str()
                .unwrap_or_default()
                .rsplit(['/', '\\'])
                .next()
                .unwrap_or_default();
            let reason = item["reason"]
                .as_str()
                .filter(|s| !s.is_empty())
                .unwrap_or("来源状态需要核查，请保留目标副本。");
            notes.push(format!("{name} · {reason}"));
        }
    }
    if retained > 5 {
        notes.push(format!("另有 {} 项仍保留或需要核查。", retained - 5));
    }
    let errors = array(&result["errors"]);
    for reason in errors.iter().filter_map(Value::as_str).take(3) {
        if !reason.is_empty() && !notes.iter().any(|text| text.ends_with(reason)) {
            notes.push(reason.to_owned());
        }
    }
    if errors.len() > 3 {
        notes.push(format!("另有 {} 条错误。", errors.len() - 3));
    }
    let local = array(&result["retained_sources"]);
    if let Some(message) = retained_message(result) {
        notes.push(message);
        if ["copied", "copied_directories"]
            .iter()
            .any(|key| result[*key].as_u64().is_some_and(|n| n > 0))
        {
            notes.push("目标副本已保留。".into());
        }
        for path in local.iter().filter_map(Value::as_str).take(3) {
            notes.push(path.to_owned());
        }
        for reason in array(&result["retained_reasons"])
            .iter()
            .filter_map(Value::as_str)
            .take(3)
        {
            if !reason.is_empty() && !notes.iter().any(|note| note == reason) {
                notes.push(reason.into());
            }
        }
    }
    let skipped = result["skipped"].as_u64().unwrap_or_default();
    if skipped != 0 && skipped_archive_update(result).is_none() {
        notes.push(format!("已跳过 {skipped} 项。"));
    }
    let missing = array(&result["metadata_not_merged"]);
    if let Some(message) = metadata_message(result) {
        notes.push(message);
        for path in missing.iter().filter_map(Value::as_str).take(3) {
            if !notes.iter().any(|note| note == path) {
                notes.push(path.to_owned());
            }
        }
    }
    if let Some(report) = report.filter(|text| !text.trim().is_empty()) {
        notes.push(report);
    } else {
        let atime = &result["input_atime"];
        if atime["unavailable_handles"].as_u64().unwrap_or_default() > 0 {
            notes.push("部分来源文件未能启用访问时间保护。".into());
        }
        if atime["unconfirmed_sources"].as_u64().unwrap_or_default() > 0
            || atime["backend_best_effort"] == true
        {
            notes.push("部分来源文件的访问时间保护无法逐项确认。".into());
        }
    }
    let warning = partial || !errors.is_empty() || notes.len() > summary_count;
    (notes.join("\n"), warning)
}
