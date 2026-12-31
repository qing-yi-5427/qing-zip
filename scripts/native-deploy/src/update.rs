//! Keep the previous files on the same volume until both file verification
//! and installer registration succeed. A stale work area is never reused.
use super::*;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Action<'a> {
    Keep(&'a str),
    Publish(&'a str),
    Withdraw(&'a str),
    Restore(&'a str),
}

pub fn switch(
    changes: &catalog::Changes,
    mut perform: impl FnMut(Action) -> Result<()>,
    register: impl FnOnce() -> Result<()>,
) -> Result<()> {
    let mut undo = Vec::new();
    let result = (|| {
        for name in &changes.take {
            perform(Action::Keep(name))?;
            undo.push(Action::Restore(name));
        }
        for name in &changes.put {
            perform(Action::Publish(name))?;
            undo.push(Action::Withdraw(name));
        }
        register()
    })();
    if let Err(error) = result {
        let mut failed = Vec::new();
        for action in undo.into_iter().rev() {
            if let Err(e) = perform(action) {
                failed.push(e);
            }
        }
        return Err(match failed.first() {
            Some(e) => format!("{error} 未能完全恢复原文件。请保留 {PENDING} 中的备份。{e}"),
            None => error,
        });
    }
    Ok(())
}

fn empty_dirs(root: &Path, names: &[String]) {
    let mut parents: Vec<_> = names
        .iter()
        .flat_map(|name| Path::new(name).ancestors().skip(1))
        .filter(|p| !p.as_os_str().is_empty())
        .collect();
    parents.sort_by_key(|p| (std::cmp::Reverse(p.components().count()), *p));
    parents.dedup();
    for relative in parents {
        let path = root.join(relative);
        if files::directory(&path, false) == Ok(true) {
            let _ = fs::remove_dir(path);
        }
    }
}

// Reserve a fresh ordinary directory. Never merge with a previous backup.
fn reserve_backup(root: &Path) -> Result<std::path::PathBuf> {
    for i in 1..=100 {
        let name = if i == 1 {
            "qing-zip-legacy-python".to_owned()
        } else {
            format!("qing-zip-legacy-python-{i}")
        };
        let dest = root.join(name);
        match fs::create_dir(&dest) {
            Ok(()) => return Ok(dest),
            Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => continue,
            Err(e) => return Err(format!("无法备份旧版组件。{e}")),
        }
    }
    Err("无法分配新的旧版组件备份目录。请检查安装位置。".into())
}

pub fn apply(
    root: &Path,
    source: &Path,
    old: &Files,
    new: &Files,
    changes: &catalog::Changes,
    register: impl FnOnce() -> Result<()>,
) -> Result<String> {
    let pending = root.join(PENDING);
    fs::create_dir(&pending)
        .map_err(|e| format!("无法建立安装暂存目录。请检查是否有其他安装程序正在运行。{e}"))?;
    let mut saved = pending.join("previous");
    let next = pending.join("new");
    let mut staged = Vec::new();
    let result = (|| {
        for name in &changes.put {
            files::copy(&source.join(name), &next.join(name), &new[name])?;
            staged.push(name.clone());
        }
        if changes.retain_orphan_backup {
            saved = reserve_backup(root)?;
        }
        switch(
            changes,
            |action| {
                let (src, dst, name, record) = match action {
                    Action::Keep(n) => (root, saved.as_path(), n, old),
                    Action::Publish(n) => (next.as_path(), root, n, new),
                    Action::Withdraw(n) => (root, next.as_path(), n, new),
                    Action::Restore(n) => (saved.as_path(), root, n, old),
                };
                files::move_checked(&src.join(name), &dst.join(name), &record[name])
            },
            register,
        )
    })();
    if result.is_ok() && !changes.retain_orphan_backup {
        for name in &changes.take {
            let _ = files::discard_checked(&saved.join(name), &old[name]);
        }
        empty_dirs(root, &changes.take);
    } else if result.is_err() {
        // Even during rollback never discard original files. Keep the
        // backup in place if an occupant prevented its restoration.
        for name in &staged {
            let _ = files::discard_checked(&next.join(name), &new[name]);
        }
    }
    empty_dirs(&next, &changes.put);
    empty_dirs(&saved, &changes.take);
    let _ = fs::remove_dir(&next);
    let _ = fs::remove_dir(&saved);
    let left = if fs::remove_dir(&pending).is_err() {
        format!(
            "暂存目录「{}」中仍有文件，请先核对内容再清理。",
            pending.display()
        )
    } else {
        String::new()
    };
    let backup = if changes.retain_orphan_backup && saved.exists() {
        format!("旧版组件已备份到「{}」。", saved.display())
    } else {
        String::new()
    };
    result.map_err(|e| format!("{e}{left}{backup}"))?;
    if changes.retain_orphan_backup {
        return Ok(format!("{backup}{left}"));
    }
    if let Some(name) = changes.preserved.first() {
        Ok(format!(
            "保留了 {} 个更改过的文件，包括「{name}」。{left}",
            changes.preserved.len()
        ))
    } else {
        Ok(left)
    }
}
