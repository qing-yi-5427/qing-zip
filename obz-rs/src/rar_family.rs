//! Bounded RAR discovery for error messages and explicit recovery. A matching
//! name never implies that a volume belongs to an archive or is safe to publish.
use std::collections::BTreeMap;
use std::fs::{self, File};
use std::io::Read;
use std::path::{Path, PathBuf};

pub(crate) const MAX_VOLUMES: usize = 1024;
const MAX_DIRECTORY: usize = 200_000;
const SIGNATURE: &[u8] = b"Rar!\x1aRev";

#[derive(Debug)]
pub(crate) struct Family {
    pub parent: PathBuf,
    prefix: String,
    width: usize, // zero is .rar, .r00, .r01, ...
    pub files: BTreeMap<usize, String>,
    pub recovery: Vec<String>,
}

fn positive(s: &str) -> Option<usize> {
    if s.is_empty() || s.len() > 9 || !s.bytes().all(|b| b.is_ascii_digit()) {
        return None;
    }
    s.parse().ok().filter(|&n| n > 0)
}

pub(crate) fn old_rev(s: &str) -> Option<(usize, usize, usize)> {
    let mut parts = s.split('_');
    let data = positive(parts.next()?)?;
    let count = positive(parts.next()?)?;
    let row = positive(parts.next()?)?;
    (parts.next().is_none() && row <= count && data + count <= 255).then_some((
        data,
        count,
        row - 1,
    ))
}

fn old_part(ext: &str) -> Option<usize> {
    if ext == "rar" {
        return Some(1);
    }
    let b = ext.as_bytes();
    if b.len() == 3 && (b'r'..=b'z').contains(&b[0]) && b[1..].iter().all(u8::is_ascii_digit) {
        return Some(2 + (b[0] - b'r') as usize * 100 + ext[1..].parse::<usize>().ok()?);
    }
    None
}

fn part(leaf: &str) -> Option<(&str, &str, &str)> {
    let (base, ext) = leaf.rsplit_once('.')?;
    let i = base.rfind(".part")? + 5;
    let digits = &base[i..];
    match ext {
        "rar" if positive(digits).is_some() => (),
        "rev" if positive(digits).is_some() || old_rev(digits).is_some() => (),
        _ => return None,
    }
    Some((&base[..i], digits, ext))
}

/// Identify a possible recovery-volume family without touching the file
/// system. This hint only chooses a dialog. Discovery and verification still
/// run on the original path before the engine can publish a recovered copy.
pub fn rar_recovery_group(path: &Path) -> Option<PathBuf> {
    let leaf = path.file_name()?.to_str()?;
    let (stem, ext) = leaf.rsplit_once('.')?;
    if !ext.eq_ignore_ascii_case("rev") || stem.len() < 6 {
        return None;
    }
    let lower = leaf.to_ascii_lowercase();
    let (prefix, _, _) = part(&lower)?;
    Some(path.with_file_name(prefix))
}

impl Family {
    pub fn discover(path: &Path) -> Option<Self> {
        let leaf = path.file_name()?.to_str()?;
        let lower = leaf.to_ascii_lowercase();
        let (prefix, width) = if let Some((p, digits, _)) = part(&lower) {
            (
                &leaf[..p.len()],
                if digits.starts_with('0') {
                    digits.len()
                } else {
                    1
                },
            )
        } else {
            let (stem, ext) = lower.rsplit_once('.')?;
            old_part(ext)?;
            (&leaf[..stem.len()], 0)
        };
        let parent = path
            .parent()
            .filter(|p| !p.as_os_str().is_empty())
            .unwrap_or(Path::new("."));
        let mut family = Self {
            parent: parent.to_owned(),
            prefix: prefix.into(),
            width,
            files: BTreeMap::new(),
            recovery: Vec::new(),
        };
        for (i, entry) in fs::read_dir(parent).ok()?.enumerate() {
            if i >= MAX_DIRECTORY {
                return None;
            }
            let entry = entry.ok()?;
            let Ok(name) = entry.file_name().into_string() else {
                continue;
            };
            if !name
                .get(..prefix.len())
                .is_some_and(|p| p.eq_ignore_ascii_case(prefix))
            {
                continue;
            }
            if !entry.file_type().ok()?.is_file() {
                continue;
            }
            let key = name.to_ascii_lowercase();
            let n = if width != 0 {
                let Some((p, digits, ext)) = part(&key) else {
                    continue;
                };
                if p.len() != prefix.len() {
                    continue;
                }
                if ext == "rev" {
                    if family.recovery.len() == MAX_VOLUMES {
                        return None;
                    }
                    family.recovery.push(name);
                    continue;
                }
                let n = positive(digits)?;
                if digits.starts_with('0') {
                    family.width = family.width.max(digits.len());
                }
                n
            } else {
                let Some(n) = key[prefix.len()..].strip_prefix('.').and_then(old_part) else {
                    continue;
                };
                n
            };
            if n > MAX_VOLUMES || family.files.insert(n, name).is_some() {
                return None;
            }
        }
        if family
            .files
            .iter()
            .any(|(&n, leaf)| !family.name(n).eq_ignore_ascii_case(leaf))
        {
            return None;
        }
        family.recovery.sort_unstable();
        Some(family)
    }

    pub fn name(&self, n: usize) -> String {
        let prefix = &self.prefix;
        if self.width != 0 {
            format!("{prefix}{n:0width$}.rar", width = self.width)
        } else if n == 1 {
            format!("{prefix}.rar")
        } else {
            let ext = (b'r' + ((n - 2) / 100) as u8) as char;
            format!("{prefix}.{ext}{:02}", (n - 2) % 100)
        }
    }

    pub fn old_rev_info(&self, leaf: &str) -> Option<(usize, usize, usize)> {
        old_rev(part(&leaf.to_ascii_lowercase())?.1)
    }

    pub fn problem(&self, reported_missing: bool) -> Option<String> {
        let last = *self.files.keys().next_back()?;
        if self.width == 0 && last == 1 && !reported_missing {
            return None;
        }
        // A checksum-validated REV directory can name a missing tail. Without
        // it, do not guess how many parts should follow the highest number.
        let known = self
            .recovery
            .iter()
            .take(4)
            .find_map(|name| {
                let mut file = crate::engine_stream::pin(&self.parent.join(name)).ok()?;
                let (meta, header) = rev_header(&mut file).ok()??;
                let count = usize::from(meta.data_count);
                (count >= last && count <= MAX_VOLUMES && file.metadata().ok()?.len() > header)
                    .then_some(count)
            })
            .unwrap_or(last);
        let mut gaps = (1..=known)
            .filter(|n| !self.files.contains_key(n))
            .map(|n| self.name(n));
        let mut names = gaps.by_ref().take(8).collect::<Vec<_>>();
        if gaps.next().is_some() {
            names.push("…".into());
        }
        if names.is_empty() {
            Some(format!(
                "archive volumes may be incomplete after: {}",
                self.name(last)
            ))
        } else {
            Some(format!("missing archive volume: {}", names.join("、")))
        }
    }
}

// Parse only the bounded metadata block. The payload length comes from the
// pinned file, NOT from the header-only slice. Repair verifies its full CRC.
pub(crate) fn rev_header(
    file: &mut File,
) -> Result<Option<(rars::rar50::Rev5VolumeMeta, u64)>, String> {
    let mut head = vec![0u8; 16];
    file.read_exact(&mut head).map_err(|e| e.to_string())?;
    if !head.starts_with(SIGNATURE) {
        return Ok(None);
    }
    let size = u32::from_le_bytes(head[12..].try_into().unwrap()) as usize;
    if !(11..=0x100000).contains(&size) {
        return Err("无效的 REV 卷头长度".into());
    }
    head.resize(size + 16, 0);
    file.read_exact(&mut head[16..])
        .map_err(|e| e.to_string())?;
    let meta =
        rars::rar50::Rev5VolumeMeta::parse(&head).map_err(|e| format!("REV 卷头校验失败：{e}"))?;
    Ok(Some((meta, head.len() as u64)))
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn old_and_numbered_gaps_preserve_spelling_and_bound_the_message() {
        let dir = tempfile::tempdir().unwrap();
        let touch = |s: &str| fs::write(dir.path().join(s), b"x").unwrap();
        let message = |s: &str| {
            Family::discover(&dir.path().join(s))
                .unwrap()
                .problem(true)
                .unwrap()
        };
        touch("资料.part01.rar");
        touch("资料.part04.rar");
        touch("资料.part02.rar.bak");
        assert_eq!(
            message("资料.part04.rar"),
            "missing archive volume: 资料.part02.rar、资料.part03.rar"
        );
        touch("旧.rar");
        touch("旧.r01");
        assert_eq!(message("旧.r01"), "missing archive volume: 旧.r00");
        touch("旧.r00");
        assert_eq!(
            message("旧.rar"),
            "archive volumes may be incomplete after: 旧.r01"
        );
        assert!(old_rev("4_2_0").is_none());
        assert_eq!(old_rev("4_2_1"), Some((4, 2, 0)));
    }
}
