//! The native installer must distinguish a known, already-working shortcut
//! from a same-name file owned by the user. Preserve the legacy record bytes.
use super::*;
use crate::associations::RegistryStore;

#[derive(Clone, Copy, Eq, PartialEq)]
pub(super) enum Policy {
    Legacy,
    Native,
}

pub(super) const CONFLICT: &str = "保留了无法核对归属的快捷方式或原有记录。";

fn prefix(owner: &Path, link: &Path) -> Vec<u8> {
    let mut data = Vec::new();
    for path in [owner, link] {
        data.extend(
            path.as_os_str()
                .encode_wide()
                .chain(Some(0))
                .flat_map(u16::to_le_bytes),
        );
    }
    data
}

pub(super) fn stamp(
    owner: &Path,
    link: &Path,
    identity: [u32; 3],
    bytes: &[u8],
) -> io::Result<RawValue> {
    let mut data = prefix(owner, link);
    for value in identity {
        data.extend(value.to_le_bytes());
    }
    data.extend(bytes);
    if data.len() > 65536 {
        return Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            "shortcut ownership record too large",
        ));
    }
    Ok(RawValue {
        kind: REG_BINARY,
        data,
    })
}

pub(super) fn review(
    reg: &dyn RegistryStore,
    owner: &Path,
    slot: &str,
    link: &Path,
) -> Result<Option<RawValue>, String> {
    let previous = reg.read(&record_key(), slot)?;
    if let Some(record) = &previous {
        let bytes = record
            .data
            .strip_prefix(prefix(owner, link).as_slice())
            .and_then(|fields| fields.get(std::mem::size_of::<[u32; 3]>()..))
            .ok_or(CONFLICT)?;
        if record.kind != REG_BINARY
            || record.data.len() > 65536
            || bytes.len() > MAX_LINK
            || !bytes.starts_with(HEADER)
        {
            return Err(CONFLICT.into());
        }
    }
    Ok(previous)
}

pub(super) fn confirm(
    reg: &dyn RegistryStore,
    slot: &str,
    saved: &RawValue,
    actual: Option<&RawValue>,
) -> Result<(), String> {
    if actual != Some(saved) {
        return Err(CONFLICT.into());
    }
    unchanged(reg, slot, Some(saved))
}

pub(super) fn unchanged(
    reg: &dyn RegistryStore,
    slot: &str,
    expected: Option<&RawValue>,
) -> Result<(), String> {
    if reg.read(&record_key(), slot)?.as_ref() != expected {
        return Err(CONFLICT.into());
    }
    Ok(())
}

pub(super) fn publish(
    reg: &dyn RegistryStore,
    slot: &str,
    previous: Option<&RawValue>,
    new: &RawValue,
) -> Result<(), String> {
    let key = record_key();
    unchanged(reg, slot, previous)?;
    reg.write(&key, slot, Some(new))?;
    unchanged(reg, slot, Some(new))
}

pub(super) fn retire(
    reg: &dyn RegistryStore,
    slot: &str,
    removed: &RawValue,
) -> Result<(), String> {
    let key = record_key();
    unchanged(reg, slot, Some(removed))?;
    reg.write(&key, slot, None)?;
    unchanged(reg, slot, None)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::associations::{simulated::Memory, string_value};
    const SLOT: &str = "desktop";

    #[test]
    fn only_an_unchanged_record_and_matching_shortcut_identity_count_as_success() {
        let reg = Memory::default();
        let exe = Path::new(r"C:\示例\qing-zip.exe");
        let link = Path::new(r"C:\示例\快捷方式.lnk");
        let record = stamp(exe, link, [1, 2, 3], HEADER).unwrap();
        assert_eq!(review(&reg, exe, SLOT, link).unwrap(), None);
        assert!(confirm(&reg, SLOT, &record, Some(&record)).is_err());
        publish(&reg, SLOT, None, &record).unwrap();
        let saved = review(&reg, exe, SLOT, link).unwrap().unwrap();
        confirm(&reg, SLOT, &saved, Some(&record)).unwrap();
        for actual in [
            None,
            Some(stamp(exe, link, [1, 2, 4], HEADER).unwrap()),
            Some(stamp(exe, link, [1, 2, 3], b"user shortcut").unwrap()),
        ] {
            assert!(confirm(&reg, SLOT, &saved, actual.as_ref()).is_err());
        }
        for (other, path) in [
            (Path::new(r"D:\Portable\qing-zip.exe"), link),
            (exe, Path::new(r"C:\Other.lnk")),
        ] {
            assert!(review(&reg, other, SLOT, path).is_err());
        }
        assert!(publish(&reg, SLOT, None, &record).is_err());
        retire(&reg, SLOT, &saved).unwrap();
        assert_eq!(review(&reg, exe, SLOT, link).unwrap(), None);
    }

    #[test]
    fn malformed_or_replaced_shortcut_receipts_are_never_overwritten_or_retired() {
        let reg = Memory::default();
        let exe = Path::new(r"C:\示例\qing-zip.exe");
        let link = Path::new(r"C:\示例\快捷方式.lnk");
        let record = stamp(exe, link, [1, 2, 3], HEADER).unwrap();
        let mut wrong = record.clone();
        wrong.kind = string_value("").kind;
        let key = record_key();
        for malformed in [
            wrong,
            string_value("other"),
            stamp(exe, link, [1, 2, 3], b"other").unwrap(),
        ] {
            reg.write(&key, SLOT, Some(&malformed)).unwrap();
            assert!(review(&reg, exe, SLOT, link).is_err());
            assert!(publish(&reg, SLOT, Some(&record), &record).is_err());
            assert!(retire(&reg, SLOT, &record).is_err());
            assert_eq!(reg.read(&key, SLOT).unwrap(), Some(malformed));
        }
    }

    #[test]
    fn concurrent_shortcut_record_changes_remain_visible_after_install_or_remove() {
        let reg = Memory::default();
        let key = record_key();
        let old = stamp(
            Path::new(r"C:\app.exe"),
            Path::new(r"C:\a.lnk"),
            [1, 2, 3],
            HEADER,
        )
        .unwrap();
        let concurrent = || reg.intervene((&key, SLOT), (&key, SLOT), "replaced");
        assert!(publish(&concurrent(), SLOT, None, &old).is_err());
        assert_eq!(
            reg.read(&key, SLOT).unwrap(),
            Some(string_value("replaced"))
        );
        reg.write(&key, SLOT, Some(&old)).unwrap();
        assert!(retire(&concurrent(), SLOT, &old).is_err());
        assert_eq!(
            reg.read(&key, SLOT).unwrap(),
            Some(string_value("replaced"))
        );
    }
}
