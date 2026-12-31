//! Bind the reviewed listing to every input disk. Keep the containing
//! directory and each participating file pinned for the whole read.
use super::{edit_source::STALE_ARCHIVE, listing_revision, zip_volume_view, JobControl};
use crate::engine_stream::{self, PinnedSource};
use std::{
    fs::File,
    path::{Path, PathBuf},
};

pub struct ReviewedInput {
    anchor: PinnedSource,
    parts: Vec<(PathBuf, File)>,
    revision: String,
}

fn numbered(path: &Path, ext: &str, ctl: &JobControl) -> Result<Vec<(PathBuf, File)>, String> {
    let mut parts = Vec::new();
    let width = ext.len();
    // Numbering grows beyond three digits at part 1000.
    let width = if ext.starts_with('0') { width } else { 3 };
    let mut included = false;
    for index in 1..=65536 {
        ctl.check()?;
        let suffix = format!("{index:0width$}");
        let part = path.with_extension(&suffix);
        match engine_stream::open_source_leaf(&part) {
            Ok(file) => {
                included |= ext == suffix;
                if index == 65536 {
                    return Err("too many archive volumes".into());
                }
                parts.push((part, file));
            }
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => break,
            Err(e) => return Err(e.to_string()),
        }
    }
    if !included {
        return Err("missing archive volume".into());
    }
    Ok(parts)
}

fn family(
    path: &Path,
    anchor: &mut File,
    ctl: &JobControl,
) -> Result<Vec<(PathBuf, File)>, String> {
    let ext = path.extension().and_then(|v| v.to_str()).unwrap_or("");
    let digits = ext.len() >= 3 && ext.bytes().all(|c| c.is_ascii_digit());
    if digits
        && !path
            .file_stem()
            .and_then(|s| Path::new(s).extension())
            .is_some_and(|s| s.eq_ignore_ascii_case("zip"))
    {
        return numbered(path, ext, ctl);
    }
    #[cfg(nana_selected_worker)]
    {
        use super::selected_worker::rar_listing;
        use crate::deep_volume_plan::{classify, Member};
        // Only a RAR header indicating possible volumes justifies looking for
        // the classic .r00/.s00 or numbered .partNN.rar companions.
        if (ext.eq_ignore_ascii_case("rar")
            || ext.len() == 3
                && matches!(ext.as_bytes()[0].to_ascii_lowercase(), b'r'..=b'z')
                && ext[1..].bytes().all(|c| c.is_ascii_digit()))
            && rar_listing::rar_format(anchor)?.is_some_and(|(_, multi)| multi)
        {
            let leaf = path
                .file_name()
                .and_then(|v| v.to_str())
                .ok_or("invalid RAR name")?;
            let first = match classify(leaf, &[]) {
                Member::Later { expected, .. } if expected.ends_with(".rar") => {
                    path.with_file_name(expected)
                }
                _ => path.with_extension("rar"),
            };
            let name = first
                .file_name()
                .and_then(|n| n.to_str())
                .ok_or("invalid RAR name")?;
            let siblings = rar_listing::capture_siblings(&first, name, ctl)?
                .ok_or("cannot bind RAR family")?;
            let mut parts = vec![(
                first.clone(),
                engine_stream::open_source_leaf(&first).map_err(|e| e.to_string())?,
            )];
            parts.extend(
                siblings
                    .into_iter()
                    .map(|(n, p)| (first.with_file_name(n), p.into_handle_parts().0)),
            );
            if !parts
                .iter()
                .any(|(p, _)| p.file_name().is_some_and(|n| n.eq_ignore_ascii_case(leaf)))
            {
                return Err("RAR member outside reviewed family".into());
            }
            parts.sort_by_cached_key(|(p, _)| p.file_name().unwrap().to_ascii_lowercase());
            return Ok(parts);
        }
    }
    zip_volume_view::review_parts(path, anchor, ctl)
}

impl ReviewedInput {
    /// An explicit refresh is needed. Replaying a draft against the same
    /// expired revision cannot approve a replacement at the original path.
    pub const STALE: &'static str = STALE_ARCHIVE;

    pub fn capture(path: &Path, ctl: &JobControl) -> Result<Self, String> {
        ctl.check()?;
        let path = std::path::absolute(path).map_err(|e| e.to_string())?;
        let mut anchor = engine_stream::pin(&path)?;
        let parts = family(&path, &mut anchor, ctl)?;
        Self::from_pins(anchor, parts, ctl)
    }

    fn from_pins(
        anchor: PinnedSource,
        parts: Vec<(PathBuf, File)>,
        ctl: &JobControl,
    ) -> Result<Self, String> {
        let revision = if parts.len() <= 1 {
            listing_revision(&anchor, ctl)?
        } else {
            let mut digest = blake3::Hasher::new();
            digest.update(b"qing-zip reviewed volumes v1");
            for (part, file) in &parts {
                ctl.check()?;
                let name = part
                    .file_name()
                    .and_then(|s| s.to_str())
                    .ok_or("invalid volume name")?
                    .to_ascii_lowercase();
                digest.update(&(name.len() as u64).to_le_bytes());
                digest.update(name.as_bytes());
                digest.update(listing_revision(file, ctl)?.as_bytes());
            }
            digest.finalize().to_hex().to_string()
        };
        Ok(Self {
            anchor,
            parts,
            revision,
        })
    }
    /// A creation proof supplies all parts, including the head of a split
    /// set. Never rediscover siblings after the publisher sealed that set.
    pub(crate) fn test_created(
        path: &Path,
        check: &super::created_output::CreatedCheck,
        opts: &super::EngineOptions,
        verify: impl FnOnce(&str) -> Result<(), String>,
    ) -> Result<(String, Option<u64>), String> {
        use super::created_output::{CreatedInput, UNCONFIRMED};
        let ctl = super::control(opts);
        let CreatedInput {
            anchor,
            parts,
            split,
            digests,
        } = check.pin(path, &ctl)?;
        if split == parts.is_empty() || digests.len() != parts.len().max(1) {
            return Err(UNCONFIRMED.into());
        }
        let mut reviewed = Self::from_pins(anchor, parts, &ctl).or_else(|_| {
            ctl.check()?;
            Err(UNCONFIRMED.to_owned())
        })?;
        // Query handles while they are locked. Never follow the paths again
        // to paint a size, and never count the anchor twice for a split set.
        let bytes = if reviewed.parts.is_empty() {
            reviewed.anchor.metadata().ok().map(|m| m.len())
        } else {
            reviewed.parts.iter().try_fold(0u64, |total, (_, file)| {
                total.checked_add(file.metadata().ok()?.len())
            })
        };
        zip_volume_view::with_created(
            path,
            &mut reviewed.anchor,
            &mut reviewed.parts,
            &digests,
            opts,
            verify,
        )?;
        ctl.check()?;
        check.confirm(reviewed.revision())?;
        Ok((reviewed.revision, bytes))
    }

    pub fn revision(&self) -> &str {
        &self.revision
    }
    /// Use the same pinned family as the revision, including classic .rar and terminal .zip names.
    pub fn is_multi_volume(&self) -> bool {
        self.parts.len() > 1
    }
    pub fn checked(
        path: &Path,
        expected: Option<&str>,
        ctl: &JobControl,
    ) -> Result<Option<Self>, String> {
        let Some(expected) = expected else {
            return Ok(None);
        };
        if !expected.is_empty() {
            if let Ok(pin) = Self::capture(path, ctl) {
                if pin.revision() == expected {
                    return Ok(Some(pin));
                }
            }
        }
        ctl.check()?;
        Err(Self::STALE.into())
    }
}
