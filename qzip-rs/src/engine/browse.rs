//! Information shared by the home-page and ordinary listing routes. Editing
//! and output operations still perform their own fresh capability checks.
use super::{zip_projection, EngineOptions, Entry, NameConflict};
use std::io::Read;
use std::path::Path;

#[derive(Debug, Default, Clone, serde::Serialize)]
pub struct Details {
    pub format: String,
    pub editable: bool,
    pub conflicts: Vec<NameConflict>,
    pub encodings: Vec<crate::zip_names::Candidate>,
}
impl Details {
    // Ordinary CLI listings retain the existing wire shape. Conflicting ZIPs
    // previously failed, and need the original names and stable row indices.
    pub fn hide_from_cli(&self) -> bool {
        self.conflicts.is_empty()
    }
}

fn identify(file: &mut std::fs::File) -> &'static str {
    let mut b = [0u8; 512];
    let Ok(n) = file.read(&mut b) else {
        return "unknown";
    };
    let b = &b[..n];
    if b.starts_with(b"PK\x03\x04") || b.starts_with(b"PK\x05\x06") {
        "zip"
    } else if b.starts_with(b"7z\xbc\xaf'\x1c") {
        "7z"
    } else if b.starts_with(b"Rar!\x1a\x07") || b.starts_with(b"RE~^") {
        "rar"
    } else if b.starts_with(b"MSWIM\0\0\0") {
        "wim"
    } else if b.starts_with(b"\x1f\x8b") {
        "gzip"
    } else if b.starts_with(b"\xfd7zXZ\0") {
        "xz"
    } else if b.starts_with(b"BZh") {
        "bzip2"
    } else if b.starts_with(b"\x28\xb5\x2f\xfd") {
        "zstd"
    } else if b.starts_with(b"MSCF") {
        "cab"
    } else if b.starts_with(b"MZ") {
        "executable"
    } else if b.get(257..262) == Some(b"ustar") {
        "tar"
    } else {
        "unknown"
    }
}

pub fn list(
    path: &str,
    opts: &EngineOptions,
    multi_volume: bool,
    retry: bool,
) -> Result<(Vec<Entry>, Details), String> {
    let mut input = crate::engine_stream::pin(&super::absolute(path)?).ok();
    let format = input.as_mut().map_or("unknown", |file| identify(file));
    let mut details = Details {
        format: format.into(),
        editable: !multi_volume && matches!(format, "zip" | "7z" | "tar" | "wim"),
        ..Default::default()
    };
    let choices = std::sync::Arc::new(std::sync::OnceLock::new());
    let options = EngineOptions {
        name_choices: Some(choices.clone()),
        ..opts.clone()
    };
    let opts = &options;
    let result = if retry {
        crate::operations::list_archive(path, opts)
    } else {
        crate::operations::list_archive_once(path, opts)
    };
    details.encodings = choices.get().cloned().unwrap_or_default();
    #[cfg(nana_selected_worker)]
    if format == "zip" && !multi_volume && !crate::machine_policy::scope().restricted() {
        let needs_ordinals = match &result {
            Err(reason) => zip_projection::collision_error(reason),
            Ok(entries) => zip_projection::file_parent(entries),
        };
        if needs_ordinals {
            // The direct decoder binds the complete, checked manifest and the
            // output mask by ordinal. Never pass aliases to a path-based codec.
            let mut file = input.take().ok_or("无法固定同名条目的原包")?;
            let detected = crate::operations::with_name_codepage(path, opts);
            let opts = detected.as_ref().unwrap_or(opts);
            let path = super::absolute(path)?;
            let prepared = super::selected_worker::direct_worker::prepare(
                &path,
                &mut file,
                opts,
                &super::control(opts),
            )?;
            if let Some((entries, pending)) = prepared {
                if pending.is_zip() && !pending.conflicts.is_empty() {
                    details.conflicts = pending.conflicts;
                    details.editable = false;
                    return Ok((entries, details));
                }
            }
            return Err(
                "duplicate or case-colliding archive names: no verified ZIP member mapping".into(),
            );
        }
    }
    if details.editable
        && format == "tar"
        && !Path::new(path)
            .extension()
            .is_some_and(|v| v.eq_ignore_ascii_case("tar"))
    {
        details.editable = false;
    }
    result.map(|entries| (entries, details))
}

/// This is the user-visible directory that will be offered as a compression
/// input. It must never include a previous extraction or the user's neighbours.
#[cfg(windows)]
pub(crate) fn repack_input(
    path: &str,
    dest: &str,
    opts: &EngineOptions,
) -> Result<serde_json::Value, String> {
    use super::{
        absolute, control, directory_identity, validate_name, validate_transaction_root,
        CheckedDirectories,
    };
    use std::{fs::File, os::windows::fs::OpenOptionsExt};
    let ctl = control(opts);
    ctl.check()?;
    let output = absolute(dest)?;
    let leaf = output
        .file_name()
        .and_then(|s| s.to_str())
        .ok_or("请指定新的解压文件夹")?;
    if validate_name(leaf)?.as_os_str() != leaf {
        return Err("文件夹名称无效".into());
    }
    let parent = output.parent().ok_or("请先选择保存位置")?;
    let mut guards = CheckedDirectories::default();
    guards.check(parent)?;
    let pin = File::options()
        .access_mode(0x20081)
        .share_mode(3)
        .custom_flags(0x02200000)
        .open(parent)
        .map_err(|e| e.to_string())?;
    validate_transaction_root(&pin, parent)?;
    let created = crate::private_stage::create_output_directory(&pin, leaf.as_ref())
        .map_err(|_| "无法新建解压文件夹，请检查是否重名或换一个位置")?;
    let root = File::options()
        .access_mode(0x20081)
        .share_mode(3)
        .custom_flags(0x02200000)
        .open(&output)
        .map_err(|e| e.to_string())?;
    validate_transaction_root(&root, &output)?;
    if directory_identity(&created)? != directory_identity(&root)? {
        return Err("新建文件夹已变化，请重新选择".into());
    }
    let result = crate::operations::extract_archive(path, dest, opts);
    if result.is_err() {
        // Never recurse or discard any partial/user-supplied output.
        drop(root);
        if let Ok(file) = File::options()
            .access_mode(0x10080)
            .share_mode(7)
            .custom_flags(0x02200000)
            .open(&output)
        {
            if directory_identity(&created)? == directory_identity(&file)? {
                crate::private_stage::delete_empty_directory(&file);
            }
        }
    }
    let files = result?;
    Ok(serde_json::json!({"files": files, "destination": output}))
}
