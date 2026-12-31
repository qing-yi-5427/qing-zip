//! Only the two per-user installer records. File associations and shortcuts
//! remain the responsibility of the verified application.
use super::*;
use std::io::{self, ErrorKind};
use winreg::{
    RegKey, RegValue,
    enums::*,
    types::{FromRegValue, ToRegValue},
};

const INSTALLER: &str = r"Software\qing-zip\Installer";
const PROGRAM: &str = r"Software\Microsoft\Windows\CurrentVersion\Uninstall\qing-zip";
const VERSION: Slot = (PROGRAM, "DisplayVersion");
const RECEIPT: Slot = (INSTALLER, "NativePackageFiles");
type Slot = (&'static str, &'static str);
pub type Entries = BTreeMap<Slot, RegValue<'static>>;

fn value(v: impl ToRegValue) -> RegValue<'static> {
    let raw = v.to_reg_value();
    RegValue {
        bytes: raw.bytes.into_owned().into(),
        vtype: raw.vtype,
    }
}

pub fn entries(root: &str, version: &str, receipt: Option<&str>) -> Entries {
    let uninstall = format!("\"{root}\\Uninstall.exe\"");
    let mut entries = Entries::from([
        ((INSTALLER, "InstallDir"), value(root)),
        ((PROGRAM, "DisplayName"), value("qing-zip")),
        (VERSION, value(version)),
        (
            (PROGRAM, "DisplayIcon"),
            value(format!(r"{root}\qing-zip.exe,0")),
        ),
        ((PROGRAM, "InstallLocation"), value(root)),
        ((PROGRAM, "UninstallString"), value(&*uninstall)),
        (
            (PROGRAM, "QuietUninstallString"),
            value(format!("{uninstall} /S")),
        ),
        (
            (PROGRAM, "URLInfoAbout"),
            value("https://github.com/qing-yi-5427/qing-zip"),
        ),
        ((PROGRAM, "NoModify"), value(1u32)),
        ((PROGRAM, "NoRepair"), value(1u32)),
    ]);
    if let Some(text) = receipt {
        entries.insert(RECEIPT, value(text));
    }
    entries
}

fn text(snapshot: &Entries, key: Slot) -> Result<Option<String>> {
    let Some(raw) = snapshot.get(&key) else {
        return Ok(None);
    };
    String::from_reg_value(raw)
        .map(Some)
        .map_err(|_| "无法读取原安装信息。".into())
}

pub fn owner(
    snapshot: &Entries,
    root: &str,
    current: &Files,
    version: &str,
    install: bool,
) -> Result<Files> {
    if snapshot.is_empty() && install {
        return Ok(Files::new());
    }
    // A damaged record cannot identify a matching repair package. Retrying
    // Setup would hit this same check, even with the correct native version.
    let old = text(snapshot, VERSION)
        .map_err(|_| catalog::UNKNOWN_VERSION)?
        .ok_or(catalog::UNKNOWN_VERSION)?;
    let receipt = text(snapshot, RECEIPT)?;
    if snapshot != &entries(root, &old, receipt.as_deref()) {
        return Err("原安装路径或卸载信息已变更。请先核对安装位置，或使用独立便携版。".into());
    }
    catalog::previous(current, &old, version, receipt.as_deref(), install)
}

fn read((path, name): Slot) -> io::Result<Option<RegValue<'static>>> {
    let user = RegKey::predef(HKEY_CURRENT_USER);
    match user
        .open_subkey_with_flags(path, KEY_QUERY_VALUE | KEY_WOW64_64KEY)
        .and_then(|key| key.get_raw_value(name))
    {
        Ok(value) => Ok(Some(value)),
        Err(error) if error.kind() == ErrorKind::NotFound => Ok(None),
        Err(error) => Err(error),
    }
}

pub fn snapshot() -> Result<Entries> {
    let mut result = Entries::new();
    for key in entries("", "", Some("")).into_keys() {
        if let Some(v) = read(key).map_err(|e| format!("无法读取原安装信息。{e}"))? {
            result.insert(key, v);
        }
    }
    Ok(result)
}

fn change(slot: Slot, from: &Entries, to: &Entries) -> io::Result<()> {
    if read(slot)?.as_ref() != from.get(&slot) {
        return Err(io::Error::other("安装记录已变化。"));
    }
    let user = RegKey::predef(HKEY_CURRENT_USER);
    let access = KEY_SET_VALUE | KEY_WOW64_64KEY;
    let (path, name) = slot;
    match to.get(&slot) {
        Some(v) => user
            .create_subkey_with_flags(path, access)?
            .0
            .set_raw_value(name, v),
        None => user
            .open_subkey_with_flags(path, access)?
            .delete_value(name),
    }
}

pub fn replace(before: &Entries, after: &Entries) -> Result<()> {
    replace_with(before, after, snapshot, change)
}

pub fn replace_with(
    before: &Entries,
    after: &Entries,
    mut inspect: impl FnMut() -> Result<Entries>,
    mut write: impl FnMut(Slot, &Entries, &Entries) -> io::Result<()>,
) -> Result<()> {
    if &inspect()? != before {
        return Err("安装记录已变化。请关闭其他安装程序并重试。".into());
    }
    let mut changed = Vec::new();
    let result = (|| {
        for key in before
            .keys()
            .chain(after.keys())
            .copied()
            .collect::<BTreeSet<_>>()
        {
            if before.get(&key) != after.get(&key) {
                write(key, before, after).map_err(|e| format!("无法写入安装信息。{e}"))?;
                changed.push(key);
            }
        }
        // An unchanged field can also be edited while other slots are being
        // written. Confirm the complete record before retiring file backups.
        if &inspect()? != after {
            return Err("安装记录在写入期间已发生变化。".into());
        }
        Ok(())
    })();
    if let Err(error) = result {
        let mut incomplete = false;
        for updated in changed.into_iter().rev() {
            // change() checks each old value again. Never clobber a concurrent edit.
            incomplete |= write(updated, after, before).is_err();
        }
        // Another process can edit even an untouched field during recovery.
        // Confirm the whole original record, including previously absent
        // values, before saying that reversing our individual writes was enough.
        incomplete |= inspect().as_ref() != Ok(before);
        if incomplete {
            return Err(format!(
                "{error} 未能完整恢复安装信息。请保留原安装包以便修复。"
            ));
        }
        return Err(error);
    }
    Ok(())
}
