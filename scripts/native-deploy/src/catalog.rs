//! File names come from the compiled release, never from untrusted directory scans.
use super::*;
use semver::Version;

pub const OLD: &str = "0.18.0";
pub const UNKNOWN_VERSION: &str =
    "无法确认已安装的版本。请保留原目录，核对安装来源和版本。可将便携版完整解压到新目录使用。";
const FIRST_NATIVE: &str = "0.19.0-dev.1";
pub const GUI: &str = "qing-zip.exe";
pub const REMOVE: &str = "Uninstall.exe";
const CURRENT_HELPERS: [&str; 3] = ["qzip.exe", "qzip-worker.exe", "runtime/zpaq/qzip-zpaq.exe"];
const RETIRED_HELPERS: [&str; 3] = ["obz.exe", "obz-worker.exe", "runtime/zpaq/obz-zpaq.exe"];

pub type Files = BTreeMap<String, String>;

pub fn built_in() -> Result<Files> {
    // Cargo tracks option_env! and recompiles the installer when any byte
    // of the staged package changes. A stray development build cannot run.
    let files = parse(option_env!("QING_INSTALL_FILES").ok_or("缺少已验证的安装清单。")?)?;
    if !files.contains_key(CURRENT_HELPERS[0]) {
        return Err("安装包的命令行和工作进程版本不匹配。".into());
    }
    Ok(files)
}

pub fn version() -> Result<&'static str> {
    option_env!("QING_INSTALL_VERSION").ok_or("缺少安装版本。".into())
}

pub fn legacy() -> Result<Files> {
    parse(include_str!("../legacy-0.18.0.sha256"))
}

pub fn parse(text: &str) -> Result<Files> {
    let mut result = Files::new();
    let mut seen = BTreeSet::new();
    for line in text.lines() {
        let (hash, name) = line.split_once("  ").ok_or("文件记录不完整。")?;
        if hash.len() != 64
            || !hash.bytes().all(|b| b.is_ascii_hexdigit())
            || name.contains(['\\', ':', '"', '<', '>', '|', '*', '?'])
            || name.chars().any(char::is_control)
            || !name.split('/').all(files::valid_component)
            || !seen.insert(name.to_lowercase())
        {
            return Err("安装清单包含不受支持或重复的文件名。".into());
        }
        result.insert(name.into(), hash.into());
    }
    // A previous release may own the retired paths. Never accept a mixture:
    // an old receipt cannot authorize removal of a user's unrelated qzip.exe.
    if !result.contains_key(GUI) {
        return Err(format!("安装清单缺少 {GUI}。"));
    }
    let (required, forbidden) = if result.contains_key(CURRENT_HELPERS[0]) {
        (CURRENT_HELPERS, RETIRED_HELPERS)
    } else {
        (RETIRED_HELPERS, CURRENT_HELPERS)
    };
    if !required.iter().all(|name| result.contains_key(*name))
        || forbidden.iter().any(|name| seen.contains(*name))
    {
        return Err("安装清单中的命令行和工作进程缺失或版本混用。".into());
    }
    Ok(result)
}

pub fn encode(files: &Files) -> String {
    files
        .iter()
        .map(|(name, digest)| format!("{digest}  {name}\n"))
        .collect()
}

pub fn previous(
    current: &Files,
    installed: &str,
    target: &str,
    receipt: Option<&str>,
    installing: bool,
) -> Result<Files> {
    let old_version = Version::parse(installed).map_err(|_| UNKNOWN_VERSION)?;
    let package = |value| Version::parse(value).map_err(|_| "无法识别安装包的版本。");
    if old_version.cmp_precedence(&package(target)?).is_gt() {
        return Err("已安装的版本较新。请使用新版安装包。".into());
    }
    if installed == OLD && installing && receipt.is_none() {
        return legacy();
    }
    let unknown_files = "无法确认原有程序文件。请保留原目录和用户资料，核对版本与安装记录。可改用新目录中的便携版。";
    if old_version.cmp_precedence(&package(FIRST_NATIVE)?).is_lt() {
        return Err(unknown_files.into());
    }
    let old = parse(receipt.ok_or(unknown_files)?)?;
    // The receipt can authorize only known package paths. When retiring a
    // native release, add any removed names to the reviewed legacy catalog.
    let retired = legacy()?;
    if !old.contains_key(REMOVE)
        || old
            .keys()
            .any(|name| !current.contains_key(name) && !retired.contains_key(name))
    {
        return Err("安装文件记录与此版本不兼容。请使用匹配版本的安装包。".into());
    }
    if !installing
        && (installed != target
            || old.len() != current.len() + 1
            || current
                .iter()
                .any(|(name, digest)| old.get(name) != Some(digest)))
    {
        return Err("卸载程序与当前版本不匹配。请从 Windows「已安装的应用」重新卸载。".into());
    }
    Ok(old)
}

#[derive(Debug, Default)]
pub struct Changes {
    pub take: Vec<String>,
    pub put: Vec<String>,
    pub preserved: Vec<String>,
    pub retain_orphan_backup: bool,
}

/// Preserve unknown occupants and never silently adopt a portable copy.
/// Absence is repairable, even when the previous receipt lists the file.
pub fn plan(old: &Files, new: &Files, observed: &Files) -> Result<Changes> {
    let mut changes = Changes::default();
    let names: BTreeSet<_> = old.keys().chain(new.keys()).collect();
    for name in names {
        let before = old.get(name);
        let now = observed.get(name);
        let after = new.get(name);
        if now.is_some() && before != now {
            if after.is_some() {
                return Err(format!(
                    "「{name}」已有其他内容。请保留或移走该文件，再重新安装。程序不会覆盖它。"
                ));
            }
            changes.preserved.push(name.clone());
            continue;
        }
        if now == after {
            continue;
        }
        if now.is_some() {
            changes.take.push(name.clone());
        }
        if after.is_some() {
            changes.put.push(name.clone());
        }
    }
    // Stop early on a busy GUI. Expose the new entry point last.
    changes.take.sort_by_key(|n| n != GUI);
    changes.put.sort_by_key(|n| n == GUI);
    Ok(changes)
}

pub fn may_load(extra: &str) -> bool {
    let lower = extra.to_lowercase();
    let leaf = lower.rsplit('/').next().unwrap();
    leaf.ends_with(".dll")
        || leaf.ends_with(".exe.local")
        || leaf.ends_with(".exe.manifest")
        || (matches!(
            lower.as_str(),
            "runtime/7zip/codecs"
                | "runtime/7zip/formats"
                | "runtime/nanazip/codecs"
                | "runtime/nanazip/formats"
        ))
        || (lower.starts_with("runtime/python/")
            && [".py", ".pyd", ".pyc", ".zip", ".pth"]
                .iter()
                .any(|s| leaf.ends_with(s)))
}
