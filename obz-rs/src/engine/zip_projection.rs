//! Stable Windows output names for ordinary ZIPs. Decoder ordinals never
//! change. Archive names are validated before numbering, including unselected
//! items. The projection is not an editable view of the original archive.
use super::{expected_tree, path_key, validate_name, Entry};
use std::collections::{HashMap, HashSet};
use std::path::Path;

#[derive(Debug, Clone, serde::Serialize)]
pub struct Conflict {
    pub ordinal: usize,
    pub original: String,
    pub name: String,
}

pub(crate) fn collision_error(error: &str) -> bool {
    error.starts_with("duplicate or case-colliding archive names:")
        || matches!(
            error,
            "archive file is also a directory" | "conflicting archive paths"
        )
}

// A directory record is optional in ZIP. Detect a file used as a parent,
// including the case where the file appears after its child.
pub(crate) fn file_parent(entries: &[Entry]) -> bool {
    if !entries
        .iter()
        .any(|e| e.name.trim_end_matches(['/', '\\']).contains(['/', '\\']))
    {
        return false;
    }
    let files: HashSet<_> = entries
        .iter()
        .filter(|e| !e.is_dir)
        .map(|e| path_key(Path::new(&e.name)))
        .collect();
    entries.iter().any(|e| {
        let key = path_key(Path::new(&e.name));
        key.match_indices('/')
            .any(|(i, _)| files.contains(&key[..i]))
    })
}

fn numbered(name: &str, n: usize) -> String {
    let (prefix, leaf) = name
        .rsplit_once('/')
        .map_or(("", name), |(p, f)| (&name[..=p.len()], f));
    let dot = leaf.rfind('.').filter(|&i| i != 0).unwrap_or(leaf.len());
    format!("{prefix}{} ({n}){}", &leaf[..dot], &leaf[dot..])
}

pub(super) fn project(entries: &mut [Entry]) -> Result<Vec<Conflict>, String> {
    let mut occupied = HashSet::new();
    let mut dirs = HashSet::new();
    let mut explicit_dirs = HashSet::new();
    let mut counts = HashMap::new();
    let mut collision = false;
    for entry in entries.iter() {
        let path = validate_name(&entry.name)?;
        let key = path_key(&path);
        if entry.is_dir {
            if !explicit_dirs.insert(key.clone()) {
                return Err(
                    "duplicate or case-colliding archive names: multiple directory records".into(),
                );
            }
            dirs.insert(key.clone());
        } else {
            *counts.entry(key.clone()).or_insert(0usize) += 1;
        }
        collision |= !occupied.insert(key.clone());
        for (i, _) in key.match_indices('/') {
            let parent = &key[..i];
            if !dirs.contains(parent) {
                dirs.insert(parent.to_owned());
            }
        }
    }
    if !collision && !dirs.iter().any(|dir| counts.contains_key(dir)) {
        return Ok(Vec::new());
    }
    // Reserve every existing name, including implicit folders and already
    // numbered files. Never let a proposed alias take another member's name.
    if entries.iter().any(|entry| entry.encrypted) {
        return Err("duplicate or case-colliding archive names: encrypted ZIP".into());
    }
    occupied.extend(dirs.iter().cloned());
    let mut next = HashMap::new();
    let mut conflicts = Vec::new();
    let mut budget = 16usize * 1024 * 1024;
    for (index, entry) in entries.iter_mut().enumerate() {
        if entry.is_dir {
            continue;
        }
        let path = validate_name(&entry.name)?;
        let key = path_key(&path);
        if counts[&key] == 1 && !dirs.contains(&key) {
            continue;
        }
        let original = entry.name.clone();
        let normalized = path.to_string_lossy().replace('\\', "/");
        let cursor = next.entry(key).or_insert(0usize);
        loop {
            *cursor += 1;
            let name = numbered(&normalized, *cursor);
            let alias = validate_name(&name)?;
            if !occupied.insert(path_key(&alias)) {
                continue;
            }
            budget = budget
                .checked_sub(original.len() + name.len() + 48)
                .ok_or("ZIP 同名条目过多")?;
            entry.name.clone_from(&name);
            conflicts.push(Conflict {
                ordinal: index + 1,
                original,
                name,
            });
            break;
        }
    }
    expected_tree(entries.iter())?;
    Ok(conflicts)
}

// A path-only preview API cannot distinguish duplicate names. Resolve by
// ordinal through the same checked manifest as extraction and never expose
// a partially decoded item or publish a preview into the user's directory.
#[cfg(nana_selected_worker)]
pub(super) fn preview(
    path: &Path,
    source: &mut std::fs::File,
    name: &str,
    opts: &super::EngineOptions,
    limit: u64,
    prefix: bool,
) -> Result<(Vec<u8>, bool), String> {
    use super::{
        control, direct_preview_zip, new_fallback_stage, selected_worker::direct_worker,
        CheckedDirectories,
    };
    use std::io::Read;
    const MAX_PREVIEW: u64 = 32 * 1024 * 1024;
    if limit == 0 || limit > MAX_PREVIEW || !direct_preview_zip(source)? {
        return Err("invalid archive preview limit or source".into());
    }
    let wanted = validate_name(name)?;
    let ctl = control(opts);
    let options = super::EngineOptions {
        selected: vec![name.to_owned()],
        zip_salvage: true,
        control: Some(ctl.clone()),
        codepage: opts.codepage,
        ..Default::default()
    };
    let (entries, pending) = direct_worker::prepare(path, source, &options, &ctl)?
        .filter(|(_, p)| p.is_zip() && !p.conflicts.is_empty())
        .ok_or("无法确认同名条目的位置")?;
    let (index, item) = entries
        .iter()
        .enumerate()
        .find(|(_, e)| !e.is_dir && e.name == name)
        .ok_or("preview entry not found")?;
    if item.encrypted
        || !item.size_known
        || item.size > MAX_PREVIEW
        || (!prefix && item.size > limit)
    {
        return Err("此文件超过预览限制，请解压后查看".into());
    }
    let crc = u32::from_str_radix(&item.crc, 16).map_err(|_| "invalid preview CRC")?;
    let mut mask = vec![false; entries.len()];
    mask[index] = true;
    let mut parents = CheckedDirectories::default();
    let stage = new_fallback_stage(&std::env::temp_dir(), &mut parents)?;
    let mut guards = stage.guards(None)?;
    guards.check(stage.path())?;
    let target = direct_worker::Destination::Stage(mask);
    if pending.extract(&entries, stage.path(), target, &options, &mut guards, &ctl)? != 1 {
        return Err("preview entry not found".into());
    }
    let mut bytes = Vec::new();
    let file = crate::engine_stream::pin(&stage.path().join(wanted))?;
    (&*file)
        .take(item.size + 1)
        .read_to_end(&mut bytes)
        .map_err(|e| e.to_string())?;
    if bytes.len() as u64 != item.size || crc32fast::hash(&bytes) != crc {
        return Err("preview checksum mismatch".into());
    }
    ctl.check()?;
    bytes.truncate(limit as usize);
    Ok((bytes, item.size > limit))
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn aliases_do_not_consume_existing_paths() {
        assert_eq!(numbered("x/.keep", 1), "x/.keep (1)");
        assert_eq!(numbered("a.x/d.tar.gz", 8), "a.x/d.tar (8).gz");
    }
}
