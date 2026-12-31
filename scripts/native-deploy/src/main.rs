//! Internal NSIS helper. Never installed into the program directory.
//! Its release file list and version are supplied by native_installer.py.
mod catalog;
mod files;
mod registration;
mod retired_python;
mod update;

use std::{
    collections::{BTreeMap, BTreeSet},
    fs,
    io::Write,
    path::Path,
    process::ExitCode,
};

use catalog::Files;
type Result<T> = std::result::Result<T, String>;

const PENDING: &str = ".qing-zip.pending";

fn observed(root: &Path, old: &Files, new: &Files) -> Result<Files> {
    let mut result = Files::new();
    for name in old.keys().chain(new.keys()).collect::<BTreeSet<_>>() {
        if let Some(digest) = files::observed(&root.join(name))? {
            result.insert(name.clone(), digest);
        }
    }
    Ok(result)
}

fn check_modules(root: &Path, verified: &Files, old: &Files) -> Result<()> {
    for relative in [
        "",
        "runtime/nanazip",
        "runtime/7zip",
        "runtime/python",
        "runtime/zpaq",
    ] {
        let dir = root.join(relative);
        if !files::directory(&dir, false)? {
            continue;
        }
        let report = |e| format!("无法核对「{}」中的组件。{e}", dir.display());
        for item in fs::read_dir(&dir).map_err(report)? {
            let leaf = item.map_err(report)?.file_name();
            let leaf = leaf.to_str().ok_or("组件名称无法识别。")?;
            let name = if relative.is_empty() {
                leaf.into()
            } else {
                format!("{relative}/{leaf}")
            };
            if catalog::may_load(&name)
                && !old
                    .get(&name)
                    .is_some_and(|d| verified.get(&name) == Some(d))
            {
                return Err(format!(
                    "发现额外或已更改的组件「{name}」。请保留并移出该组件，或改用独立便携版。"
                ));
            }
        }
    }
    Ok(())
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Mode {
    Install,
    Check,
    Remove,
}

// Do not move a read-only file into the backup area only to discover we
// cannot retire it once the registration has committed. These checks are
// advisory. Each real move still reopens the file and verifies its bytes.
fn preflight(
    changes: &catalog::Changes,
    mut inspect: impl FnMut(&str) -> Result<()>,
) -> Result<()> {
    for name in &changes.take {
        inspect(name).map_err(|error| format!("无法移走「{name}」，尚未更改程序文件。{error}"))?;
    }
    Ok(())
}

fn run(area: &Path) -> Result<(u8, String)> {
    let mut args = std::env::args_os().skip(1);
    let action = args.next().ok_or("缺少操作。")?;
    let root_text = args
        .next()
        .and_then(|arg| arg.into_string().ok())
        .ok_or("缺少安装位置。")?;
    let invalid = "请从安装程序选择本机磁盘上的普通文件夹。";
    let mode = match action.to_str() {
        Some("install") => Mode::Install,
        Some("check") => Mode::Check,
        Some("remove") => Mode::Remove,
        _ => return Err(invalid.into()),
    };
    if args.next().is_some() || !files::valid_root(&root_text) {
        return Err(invalid.into());
    }
    let version = catalog::version()?;
    let new = catalog::built_in()?;
    let before = registration::snapshot()?;
    deploy(
        mode,
        &root_text,
        &area.join("payload"),
        version,
        new,
        &before,
        |after| registration::replace(&before, after),
    )
}

// Setup supplies a compiled manifest and the real per-user snapshot above.
// An offline test can exercise this exact file path with in-memory records.
fn deploy(
    mode: Mode,
    root_text: &str,
    source: &Path,
    version: &str,
    mut new: Files,
    before: &registration::Entries,
    replace: impl FnOnce(&registration::Entries) -> Result<()>,
) -> Result<(u8, String)> {
    let install = mode == Mode::Install;
    let root = Path::new(root_text);
    let mut old = registration::owner(before, root_text, &new, version, install)?;
    let exists = files::directory(root, false)?;
    if exists
        && root
            .join(PENDING)
            .try_exists()
            .map_err(|_| "无法核对安装位置。")?
    {
        return Err(format!(
            "上次操作尚未完成。请先保留「{}」中的备份并检查安装目录。",
            root.join(PENDING).display()
        ));
    }
    if install {
        // On reinstall preserve notes and dictionaries in the product
        // folder, but never merge into an arbitrary nonempty directory.
        if old.is_empty()
            && exists
            && !root.file_name().unwrap().eq_ignore_ascii_case("qing-zip")
            && fs::read_dir(root)
                .map_err(|_| "无法读取安装目录。")?
                .next()
                .is_some()
        {
            return Err("这个目录已有其他文件。请选择空文件夹。".into());
        }
        let digest = files::observed(&source.join(catalog::REMOVE))?.ok_or("缺少卸载程序。")?;
        new.insert(catalog::REMOVE.into(), digest);
    } else {
        new.clear();
    }
    // An uninstall can remove the registration but leave modules shipped
    // before 0.18. Never adopt an existing application or a portable copy.
    let remnants = install
        && exists
        && before.is_empty()
        && old.is_empty()
        && root
            .file_name()
            .is_some_and(|n| n.eq_ignore_ascii_case("qing-zip"))
        && files::observed(&root.join(catalog::GUI))?.is_none()
        && files::observed(&root.join(catalog::REMOVE))?.is_none();
    if remnants
        || (install
            && exists
            && old == catalog::legacy()?
            && files::observed(&root.join(catalog::GUI))?.as_ref() == old.get(catalog::GUI))
    {
        retired_python::include_verified(root, &mut old, &new)?;
    }
    let seen = observed(root, &old, &new)?;
    let mut changes = catalog::plan(&old, &new, &seen)?;
    changes.retain_orphan_backup = remnants && !changes.take.is_empty();
    preflight(&changes, |name| files::preflight_removal(&root.join(name)))?;
    if mode == Mode::Check {
        // Missing, changed or unreviewed code must never be launched with
        // an integration verb, even when the installation was once valid.
        if old.iter().any(|(name, hash)| {
            (name.ends_with(".exe") || name.starts_with("runtime/")) && seen.get(name) != Some(hash)
        }) || check_modules(root, &seen, &old).is_err()
        {
            return Ok((
                2,
                "程序组件已更改。将跳过快捷方式和关联清理，保留无法核对的文件。".into(),
            ));
        }
        return Ok((0, String::new()));
    }
    let after = if install {
        check_modules(root, &seen, &old)?;
        registration::entries(root_text, version, Some(&catalog::encode(&new)))
    } else {
        registration::Entries::new()
    };
    files::directory(root, true)?;
    let notice = update::apply(root, source, &old, &new, &changes, || {
        if install {
            let actual = observed(root, &new, &Files::new())?;
            if actual != new {
                return Err("安装期间文件发生变化。请重新安装。".into());
            }
            check_modules(root, &actual, &new)?;
        }
        replace(&after)
    })?;
    Ok((0, notice))
}

fn main() -> ExitCode {
    let Ok(exe) = std::env::current_exe() else {
        return ExitCode::FAILURE;
    };
    let Some(dir) = exe.parent() else {
        return ExitCode::FAILURE;
    };
    let (code, text) = run(dir).unwrap_or_else(|e| (1, e));
    // NSIS reads this Unicode result from its own disposable plugin
    // directory. No redirected console encoding or localized code page.
    if !text.is_empty() {
        let ini = format!(
            "\u{feff}[deploy]\r\nmessage={}\r\n",
            text.replace(['\r', '\n'], " ")
        );
        let bytes: Vec<_> = ini.encode_utf16().flat_map(u16::to_le_bytes).collect();
        if let Ok(mut file) = fs::File::create_new(dir.join("deploy.ini")) {
            let _ = file.write_all(&bytes);
        }
    }
    ExitCode::from(code)
}

#[cfg(test)]
mod tests;
