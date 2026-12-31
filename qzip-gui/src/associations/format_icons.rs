//! File-type artwork is optional. It is never a reason to modify the Windows
//! default handler, install a shell extension or trust a path from the registry.
use sha2::{Digest, Sha256};
use std::{
    fs::File,
    io::Read,
    path::{Path, PathBuf},
    sync::OnceLock,
};

#[derive(Clone, Copy, Debug, Eq, PartialEq, Ord, PartialOrd)]
pub enum Family {
    Zip,
    SevenZip,
    Rar,
    Tar,
    Archive,
}

impl Family {
    pub(super) const ALL: [Self; 5] = [
        Self::Zip,
        Self::SevenZip,
        Self::Rar,
        Self::Tar,
        Self::Archive,
    ];

    /// Select a format-specific document mark from an ASCII lowercase
    /// suffix, without the dot. Unrecognized suffixes have no specific
    /// mark. Callers decide whether the item is an archive at all.
    pub fn specific(suffix: &str) -> Option<Self> {
        match suffix {
            "zip" | "zipx" => Some(Self::Zip),
            "7z" => Some(Self::SevenZip),
            "rar" => Some(Self::Rar),
            "tar" | "tgz" | "tbz" | "tbz2" | "txz" | "tzst" | "tlz" => Some(Self::Tar),
            _ => None,
        }
    }

    /// Only the association allowlist calls this. Compound suffixes such as
    /// .tar.gz have .gz as their actual Windows extension. The outer stream
    /// alone is insufficient to claim that the file is a tarball.
    pub(super) fn for_extension(ext: &str) -> Self {
        ext.strip_prefix('.')
            .and_then(Self::specific)
            .unwrap_or(Self::Archive)
    }

    pub(super) fn progid(self) -> &'static str {
        match self {
            Self::Zip => "QingZip.Zip.1",
            Self::SevenZip => "QingZip.SevenZip.1",
            Self::Rar => "QingZip.Rar.1",
            Self::Tar => "QingZip.Tar.1",
            Self::Archive => "QingZip.Archive.1",
        }
    }

    pub(super) fn description(self) -> &'static str {
        match self {
            Self::Zip => "qing-zip ZIP 压缩文件",
            Self::SevenZip => "qing-zip 7z 压缩文件",
            Self::Rar => "qing-zip RAR 压缩文件",
            Self::Tar => "qing-zip TAR 归档文件",
            Self::Archive => "qing-zip 归档文件",
        }
    }

    fn name(self) -> &'static str {
        match self {
            Self::Zip => "zip",
            Self::SevenZip => "7z",
            Self::Rar => "rar",
            Self::Tar => "tar",
            Self::Archive => "archive",
        }
    }

    fn file(self, exe: &str) -> Option<PathBuf> {
        let parent = Path::new(exe).parent().filter(|dir| dir.is_absolute())?;
        Some(
            parent
                .join("assets")
                .join("icons")
                .join(format!("{}.ico", self.name())),
        )
    }

    pub(super) fn icon(self, exe: &str) -> Result<String, String> {
        let file = self.file(exe).ok_or("无法定位格式图标。")?;
        let text = file.to_str().ok_or("无法读取图标路径。")?;
        Ok(format!("\"{text}\",0"))
    }
}

type HashTable = &'static [(&'static str, [u8; 32])];
static HASHES: OnceLock<HashTable> = OnceLock::new();

/// The native entry point supplies the exact build's trusted icon digests.
/// Registration is process-local. This call performs no I/O on startup.
pub fn register_icon_hashes(hashes: HashTable) {
    let _ = HASHES.set(hashes);
}

#[derive(Clone, Copy, Debug, Eq, PartialEq, Default)]
pub(super) struct Icons(u8);

impl Icons {
    pub(super) fn installed(exe: &str) -> Self {
        let Some(hashes) = HASHES.get() else {
            return Self::default();
        };
        Self::verified(hashes, |family, digest| {
            family
                .file(exe)
                .is_some_and(|file| authentic(&file, digest))
        })
    }

    fn verified(hashes: &[(&str, [u8; 32])], matches: impl Fn(Family, &[u8; 32]) -> bool) -> Self {
        let mut result = Self::default();
        if hashes.len() != Family::ALL.len() {
            return result;
        }
        for family in Family::ALL {
            let Some((_, hash)) = hashes.iter().find(|(name, _)| *name == family.name()) else {
                return Self::default();
            };
            if matches(family, hash) {
                result.0 |= 1 << family as u8;
            }
        }
        result
    }

    pub(super) fn has(self, family: Family) -> bool {
        self.0 & (1 << family as u8) != 0
    }

    #[cfg(test)]
    pub(super) fn all() -> Self {
        Self((1 << Family::ALL.len()) - 1)
    }
}

const LIMIT: u64 = 4 * 1024 * 1024;

fn authentic(path: &Path, expected: &[u8; 32]) -> bool {
    if crate::desktop::no_links(path).is_err() {
        return false;
    }
    let Ok(file) = File::open(path) else {
        return false;
    };
    let Ok(metadata) = file.metadata() else {
        return false;
    };
    metadata.is_file() && exact_bytes(file, metadata.len(), expected)
}

fn exact_bytes(file: impl Read, len: u64, expected: &[u8; 32]) -> bool {
    if !(1..=LIMIT).contains(&len) {
        return false;
    }
    let mut bytes = Vec::with_capacity(len as usize);
    if file.take(len + 1).read_to_end(&mut bytes).is_err() || bytes.len() != len as usize {
        return false;
    }
    let digest: [u8; 32] = Sha256::digest(bytes).into();
    digest == *expected
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::BTreeSet;

    #[test]
    fn fixed_icon_catalog_has_unique_names_and_conservative_extension_mapping() {
        let unique = |values: [&'static str; 5]| {
            assert_eq!(values.into_iter().collect::<BTreeSet<_>>().len(), 5);
        };
        unique(Family::ALL.map(Family::name));
        unique(Family::ALL.map(Family::progid));
        for (ext, expected) in [
            (".zip", "zip"),
            (".zipx", "zip"),
            (".7z", "7z"),
            (".rar", "rar"),
            (".tar", "tar"),
            (".tbz2", "tar"),
            (".gz", "archive"),
            (".iso", "archive"),
        ] {
            let family = Family::for_extension(ext);
            assert_eq!(family.name(), expected);
            assert_eq!(
                family.icon(r"D:\文件, collections\qing-zip.exe").unwrap(),
                format!("\"D:\\文件, collections\\assets\\icons\\{expected}.ico\",0")
            );
        }
        assert!(Family::Zip.icon("qing-zip.exe").is_err());
    }

    #[test]
    fn missing_ambiguous_or_unverified_artwork_never_enables_a_format() {
        let mut table = Family::ALL.map(|family| (family.name(), [family as u8; 32]));
        let available = Icons::verified(&table, |family, _| family != Family::Rar);
        assert!(available.has(Family::SevenZip));
        assert!(!available.has(Family::Rar));
        assert_eq!(Icons::verified(&table[..4], |_, _| true), Icons::default());
        table[0] = table[1];
        assert_eq!(Icons::verified(&table, |_, _| true), Icons::default());
    }

    #[test]
    fn build_digest_requires_the_entire_unchanged_icon() {
        let bytes = b"synthetic icon".as_slice();
        let len = bytes.len() as u64;
        let digest = Sha256::digest(bytes).into();
        assert!(exact_bytes(bytes, len, &digest));
        for wrong in [0, len - 1, len + 1, LIMIT + 1] {
            assert!(!exact_bytes(bytes, wrong, &digest));
        }
        assert!(!exact_bytes(bytes, len, &[0; 32]));
        assert!(!exact_bytes(b"synthetic Icon".as_slice(), len, &digest));
        assert!(!exact_bytes(std::io::repeat(0), len, &digest));
    }
}
