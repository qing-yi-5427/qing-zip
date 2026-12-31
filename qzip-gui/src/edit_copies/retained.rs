//! One background snapshot per list. Labels and dates are presentation data;
//! only the original proof or pinned external revision authorizes an export.
use super::{external_path, indexed, CopyRecord};
use serde::Serialize;
use std::{cmp::Reverse, fs, os::windows::fs::MetadataExt, path::Path};

const UNREADABLE: &str = "暂时无法读取 · ";

#[derive(Serialize)]
pub struct RetainedView {
    pub path: String,
    pub label: String,
    pub nested: bool,
    pub selection: String,
    // Preserve the legacy wire format, the index and the selection token.
    #[serde(skip)]
    pub readable: bool,
    #[serde(skip)]
    pub modified_ms: Option<i64>,
    #[serde(skip)]
    pub bytes: Option<u64>,
}

impl RetainedView {
    pub fn origin(&self) -> &str {
        if self.readable {
            &self.label
        } else {
            self.label.strip_prefix(UNREADABLE).unwrap_or(&self.label)
        }
    }
}

fn candidates() -> Result<impl Iterator<Item = (CopyRecord, Option<fs::Metadata>)>, String> {
    let active = crate::nested::active_copy_paths();
    let (root, records) = indexed()?;
    // The index appends on registration. Keep that order newest-first as
    // the stable tie-break for equal timestamps on coarse-grained volumes.
    Ok(records.into_iter().rev().filter_map(move |record| {
        let path = Path::new(&record.path);
        let metadata = match &record.nested {
            Some(copy) if !active.contains(&record.path) => {
                // This single proof check pins the leaf and its ancestors.
                // Read attributes under that lock, never the nested payload.
                let _pin = copy.proof.pin_changed(path, &record.member, false).ok()??;
                fs::symlink_metadata(path).ok()
            }
            None if external_path(path, &root) => None,
            _ => return None,
        };
        Some((record, metadata))
    }))
}

#[cfg(test)]
pub(crate) fn retained_copy_records() -> Result<Vec<CopyRecord>, String> {
    Ok(candidates()?.map(|(record, _)| record).collect())
}

pub fn retained_edits() -> Result<Vec<RetainedView>, String> {
    let mut views = Vec::new();
    for (record, mut meta) in candidates()? {
        let mut item = serde_json::to_value(&record).map_err(|e| e.to_string())?;
        let label = if let Some(copy) = &record.nested {
            std::iter::once(copy.outer.as_str())
                .chain(copy.members.iter().map(String::as_str))
                .collect::<Vec<_>>()
                .join(" › ")
        } else {
            let path = Path::new(&record.path);
            if let Ok(pin) = qzip_core::engine::pin_archive_for_listing(path) {
                meta = pin.metadata().ok();
                if let Ok(revision) = qzip_core::engine::listing_revision(&pin, &Default::default()) {
                    item["selected_revision"] = revision.into();
                }
            } else {
                // A busy editor can still permit a read of the attributes.
                meta = fs::symlink_metadata(path).ok();
            }
            let prefix = if item["selected_revision"].is_string() {
                ""
            } else {
                UNREADABLE
            };
            format!("{prefix}{} › {}", record.parent, record.member)
        };
        let nested = record.nested.is_some();
        let readable = nested || item["selected_revision"].is_string();
        let ticks = meta.as_ref().map_or(0, MetadataExt::last_write_time);
        let view = RetainedView {
            path: record.path,
            label,
            nested,
            selection: item.to_string(),
            readable,
            modified_ms: (ticks != 0).then_some((ticks / 10_000) as i64 - 11_644_473_600_000),
            bytes: meta.as_ref().map(fs::Metadata::len),
        };
        views.push((ticks, view));
    }
    // Preserve 100 ns precision for ordering even though the UI shows seconds.
    views.sort_by_key(|(ticks, _)| Reverse(*ticks));
    Ok(views.into_iter().map(|(_, view)| view).collect())
}

#[cfg(test)]
mod tests;
